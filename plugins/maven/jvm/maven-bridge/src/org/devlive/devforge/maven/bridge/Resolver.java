package org.devlive.devforge.maven.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.List;

import org.apache.maven.model.Dependency;
import org.apache.maven.model.Parent;
import org.apache.maven.model.Repository;
import org.apache.maven.model.building.FileModelSource;
import org.apache.maven.model.building.ModelSource;
import org.apache.maven.model.resolution.ModelResolver;
import org.apache.maven.model.resolution.UnresolvableModelException;
import org.eclipse.aether.RepositorySystem;
import org.eclipse.aether.RepositorySystemSession;
import org.eclipse.aether.artifact.Artifact;
import org.eclipse.aether.artifact.DefaultArtifact;
import org.eclipse.aether.repository.RemoteRepository;
import org.eclipse.aether.repository.RepositoryPolicy;
import org.eclipse.aether.resolution.ArtifactRequest;
import org.eclipse.aether.resolution.ArtifactResolutionException;
import org.eclipse.aether.resolution.VersionRangeRequest;
import org.eclipse.aether.resolution.VersionRangeResolutionException;
import org.eclipse.aether.resolution.VersionRangeResult;

/**
 * Finds the POMs a model builds on (parents, imported BOMs): the project's own modules first,
 * then the repositories, those the POMs add included.
 *
 * <p>{@link ModelSource} is deprecated in Maven 3.9 but is what {@link ModelResolver} answers.
 */
@SuppressWarnings("deprecation")
final class Resolver implements ModelResolver {
    private final RepositorySystem system;
    private final RepositorySystemSession session;
    private final Reactor reactor;
    private final List<RemoteRepository> repositories;

    Resolver(
            RepositorySystem system,
            RepositorySystemSession session,
            Reactor reactor,
            List<RemoteRepository> repositories) {
        this.system = system;
        this.session = session;
        this.reactor = reactor;
        this.repositories = new ArrayList<>(repositories);
    }

    /** The repositories known so far, mirrors applied. */
    List<RemoteRepository> repositories() {
        return List.copyOf(repositories);
    }

    @Override
    public ModelSource resolveModel(String groupId, String artifactId, String version)
            throws UnresolvableModelException {
        File own = reactor.pom(groupId, artifactId, version);
        if (own != null) {
            return new FileModelSource(own);
        }
        Artifact pom = new DefaultArtifact(groupId, artifactId, "", "pom", version);
        try {
            File file = system.resolveArtifact(session, new ArtifactRequest(pom, repositories, null))
                    .getArtifact()
                    .getFile();
            return new FileModelSource(file);
        } catch (ArtifactResolutionException e) {
            throw new UnresolvableModelException(e.getMessage(), groupId, artifactId, version, e);
        }
    }

    @Override
    public ModelSource resolveModel(Parent parent) throws UnresolvableModelException {
        parent.setVersion(
                highest(parent.getGroupId(), parent.getArtifactId(), parent.getVersion()));
        return resolveModel(parent.getGroupId(), parent.getArtifactId(), parent.getVersion());
    }

    @Override
    public ModelSource resolveModel(Dependency dependency) throws UnresolvableModelException {
        dependency.setVersion(highest(
                dependency.getGroupId(), dependency.getArtifactId(), dependency.getVersion()));
        return resolveModel(
                dependency.getGroupId(), dependency.getArtifactId(), dependency.getVersion());
    }

    /** {@code version}, or the highest one it allows when it is a range. */
    private String highest(String groupId, String artifactId, String version)
            throws UnresolvableModelException {
        if (version == null || !(version.startsWith("[") || version.startsWith("("))) {
            return version;
        }
        Artifact pom = new DefaultArtifact(groupId, artifactId, "", "pom", version);
        try {
            VersionRangeResult found = system.resolveVersionRange(
                    session, new VersionRangeRequest(pom, repositories, null));
            if (found.getHighestVersion() == null) {
                throw new UnresolvableModelException(
                        "no version in " + version, groupId, artifactId, version);
            }
            return found.getHighestVersion().toString();
        } catch (VersionRangeResolutionException e) {
            throw new UnresolvableModelException(e.getMessage(), groupId, artifactId, version, e);
        }
    }

    @Override
    public void addRepository(Repository repository) {
        addRepository(repository, false);
    }

    @Override
    public void addRepository(Repository repository, boolean replace) {
        RemoteRepository added = remote(repository);
        for (int i = 0; i < repositories.size(); i++) {
            if (repositories.get(i).getId().equals(repository.getId())) {
                if (replace) {
                    repositories.set(i, mirrored(added));
                }
                return;
            }
        }
        repositories.add(mirrored(added));
    }

    private RemoteRepository mirrored(RemoteRepository repository) {
        return system.newResolutionRepositories(session, List.of(repository)).get(0);
    }

    /** A repository of a POM as the resolver takes it. */
    static RemoteRepository remote(Repository repository) {
        String layout = repository.getLayout() == null ? "default" : repository.getLayout();
        return new RemoteRepository.Builder(repository.getId(), layout, repository.getUrl())
                .setReleasePolicy(policy(repository.getReleases()))
                .setSnapshotPolicy(policy(repository.getSnapshots()))
                .build();
    }

    private static RepositoryPolicy policy(org.apache.maven.model.RepositoryPolicy policy) {
        if (policy == null) {
            return new RepositoryPolicy();
        }
        return new RepositoryPolicy(
                policy.isEnabled(),
                policy.getUpdatePolicy() == null
                        ? RepositoryPolicy.UPDATE_POLICY_DAILY
                        : policy.getUpdatePolicy(),
                policy.getChecksumPolicy() == null
                        ? RepositoryPolicy.CHECKSUM_POLICY_WARN
                        : policy.getChecksumPolicy());
    }

    @Override
    public ModelResolver newCopy() {
        return new Resolver(system, session, reactor, repositories);
    }
}
