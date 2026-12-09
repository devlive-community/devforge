package org.devlive.devforge.maven.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

import org.apache.maven.model.Model;
import org.eclipse.aether.artifact.Artifact;
import org.eclipse.aether.repository.WorkspaceReader;
import org.eclipse.aether.repository.WorkspaceRepository;

/**
 * The project's own modules, found by their coordinates before any repository: a module that
 * depends on another gets the other's POM and build folders, as in a Maven reactor build.
 */
final class Reactor implements WorkspaceReader {
    private final WorkspaceRepository repository = new WorkspaceRepository("reactor");
    private final Map<String, Model> models = new ConcurrentHashMap<>();

    static String key(String group, String artifact, String version) {
        return group + ":" + artifact + ":" + version;
    }

    void add(Model model) {
        models.put(key(model.getGroupId(), model.getArtifactId(), model.getVersion()), model);
    }

    /** The POM file of the module with these coordinates, if it is one. */
    File pom(String group, String artifact, String version) {
        Model model = models.get(key(group, artifact, version));
        return model == null ? null : model.getPomFile();
    }

    @Override
    public WorkspaceRepository getRepository() {
        return repository;
    }

    @Override
    public File findArtifact(Artifact artifact) {
        Model model = models.get(
                key(artifact.getGroupId(), artifact.getArtifactId(), artifact.getBaseVersion()));
        if (model == null) {
            return null;
        }
        if ("pom".equals(artifact.getExtension())) {
            return model.getPomFile();
        }
        if (model.getBuild() == null) {
            return null;
        }
        String folder = "tests".equals(artifact.getClassifier())
                ? model.getBuild().getTestOutputDirectory()
                : model.getBuild().getOutputDirectory();
        return folder == null ? null : new File(folder);
    }

    @Override
    public List<String> findVersions(Artifact artifact) {
        List<String> versions = new ArrayList<>();
        for (Model model : models.values()) {
            if (model.getGroupId().equals(artifact.getGroupId())
                    && model.getArtifactId().equals(artifact.getArtifactId())) {
                versions.add(model.getVersion());
            }
        }
        return versions;
    }
}
