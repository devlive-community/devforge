package org.devlive.devforge.maven.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.concurrent.ConcurrentHashMap;

import org.apache.maven.model.Build;
import org.apache.maven.model.Model;
import org.apache.maven.model.Plugin;
import org.apache.maven.model.Resource;
import org.apache.maven.model.building.DefaultModelBuilder;
import org.apache.maven.model.building.DefaultModelBuilderFactory;
import org.apache.maven.model.building.DefaultModelBuildingRequest;
import org.apache.maven.model.building.ModelBuildingException;
import org.apache.maven.model.building.ModelBuildingRequest;
import org.apache.maven.model.building.ModelCache;
import org.apache.maven.model.building.ModelProblem;
import org.apache.maven.repository.internal.MavenRepositorySystemUtils;
import org.codehaus.plexus.util.xml.Xpp3Dom;
import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.Call;
import org.eclipse.aether.DefaultRepositoryCache;
import org.eclipse.aether.DefaultRepositorySystemSession;
import org.eclipse.aether.RepositorySystem;
import org.eclipse.aether.artifact.Artifact;
import org.eclipse.aether.artifact.ArtifactProperties;
import org.eclipse.aether.artifact.ArtifactType;
import org.eclipse.aether.artifact.ArtifactTypeRegistry;
import org.eclipse.aether.artifact.DefaultArtifact;
import org.eclipse.aether.artifact.DefaultArtifactType;
import org.eclipse.aether.collection.CollectRequest;
import org.eclipse.aether.graph.Dependency;
import org.eclipse.aether.graph.DependencyNode;
import org.eclipse.aether.graph.Exclusion;
import org.eclipse.aether.repository.LocalRepository;
import org.eclipse.aether.repository.RemoteRepository;
import org.eclipse.aether.resolution.DependencyRequest;
import org.eclipse.aether.resolution.DependencyResolutionException;
import org.eclipse.aether.resolution.DependencyResult;
import org.eclipse.aether.supplier.RepositorySystemSupplier;
import org.eclipse.aether.transfer.AbstractTransferListener;
import org.eclipse.aether.transfer.TransferCancelledException;
import org.eclipse.aether.transfer.TransferEvent;
import org.eclipse.aether.util.graph.visitor.PreorderNodeListGenerator;
import org.eclipse.aether.util.repository.DefaultMirrorSelector;

/**
 * Reads a Maven project the way Maven does: each module's effective POM (parents, imported
 * BOMs, profiles, interpolation), then its dependencies with their transitive ones, conflicts
 * settled as Maven settles them, downloaded into the local repository when missing.
 *
 * <p>Answers {@code {modules: [{pom, groupId, artifactId, version, packaging, name?, build:
 * {sourceDirectory, testSourceDirectory, outputDirectory, testOutputDirectory, directory,
 * resources, testResources}, compiler: {release?, source?, target?}, dependencies: [{groupId,
 * artifactId, version, classifier, extension, scope, optional, file?}], problems: [..]}]}}; a
 * module whose POM could not be read is left out, with its problems in {@code problems}.
 */
final class Importer {
    private static final String CENTRAL = "https://repo.maven.apache.org/maven2";

    private final Request request;
    private final Call call;
    private final RepositorySystem system;
    private final DefaultRepositorySystemSession session;
    private final Reactor reactor = new Reactor();
    private final List<RemoteRepository> repositories;
    private final Properties systemProperties = new Properties();
    private final Properties userProperties = new Properties();
    private final Map<String, Object> cache = new ConcurrentHashMap<>();

    Importer(Request request, Call call) {
        this.request = request;
        this.call = call;
        this.system = new RepositorySystemSupplier().get();
        this.session = MavenRepositorySystemUtils.newSession();
        session.setCache(new DefaultRepositoryCache());
        session.setLocalRepositoryManager(
                system.newLocalRepositoryManager(session, new LocalRepository(request.localRepository())));
        session.setOffline(request.offline());
        DefaultMirrorSelector mirrors = new DefaultMirrorSelector();
        for (Request.Mirror mirror : request.mirrors()) {
            mirrors.add(mirror.id(), mirror.url(), "default", false, false, mirror.mirrorOf(), "*");
        }
        session.setMirrorSelector(mirrors);
        systemProperties.putAll(System.getProperties());
        System.getenv().forEach((name, value) -> systemProperties.put("env." + name, value));
        userProperties.putAll(request.userProperties());
        session.setSystemProperties(systemProperties);
        session.setUserProperties(userProperties);
        session.setTransferListener(new AbstractTransferListener() {
            @Override
            public void transferInitiated(TransferEvent event) throws TransferCancelledException {
                stopWhenCancelled();
            }

            @Override
            public void transferProgressed(TransferEvent event) throws TransferCancelledException {
                stopWhenCancelled();
            }
        });
        session.setWorkspaceReader(reactor);
        RemoteRepository central = new RemoteRepository.Builder("central", "default", CENTRAL).build();
        this.repositories = system.newResolutionRepositories(session, List.of(central));
    }

    private void stopWhenCancelled() throws TransferCancelledException {
        if (call.cancelled()) {
            throw new TransferCancelledException();
        }
    }

    private void checkCancelled() throws BridgeException {
        if (call.cancelled()) {
            throw new BridgeException("task.cancelled");
        }
    }

    Map<String, Object> run() throws BridgeException {
        List<Map<String, Object>> problems = new ArrayList<>();
        List<Model> models = new ArrayList<>();
        int total = request.poms().size() * 2;
        int done = 0;
        for (File pom : request.poms()) {
            checkCancelled();
            Model model = build(pom, problems);
            if (model != null) {
                reactor.add(model);
                models.add(model);
            }
            progress(++done, total);
        }
        List<Object> modules = new ArrayList<>();
        for (Model model : models) {
            checkCancelled();
            modules.add(module(model));
            progress(++done, total);
        }
        Map<String, Object> answer = new LinkedHashMap<>();
        answer.put("modules", modules);
        answer.put("problems", problems);
        return answer;
    }

    private void progress(int done, int total) {
        call.notify("$/progress", Map.of("done", (long) done, "total", (long) total));
    }

    /** The effective model of {@code pom}, or null with its errors added to {@code problems}. */
    private Model build(File pom, List<Map<String, Object>> problems) {
        DefaultModelBuildingRequest building = new DefaultModelBuildingRequest();
        building.setPomFile(pom);
        building.setValidationLevel(ModelBuildingRequest.VALIDATION_LEVEL_MINIMAL);
        building.setProcessPlugins(false);
        building.setTwoPhaseBuilding(false);
        building.setLocationTracking(false);
        building.setSystemProperties(systemProperties);
        building.setUserProperties(userProperties);
        building.setActiveProfileIds(request.activeProfiles());
        building.setInactiveProfileIds(request.inactiveProfiles());
        building.setModelResolver(new Resolver(system, session, reactor, repositories));
        building.setModelCache(new ModelCache() {
            @Override
            public void put(String groupId, String artifactId, String version, String tag, Object data) {
                cache.put(groupId + ":" + artifactId + ":" + version + ":" + tag, data);
            }

            @Override
            public Object get(String groupId, String artifactId, String version, String tag) {
                return cache.get(groupId + ":" + artifactId + ":" + version + ":" + tag);
            }
        });
        DefaultModelBuilder builder = new DefaultModelBuilderFactory().newInstance();
        try {
            Model model = builder.build(building).getEffectiveModel();
            model.setPomFile(pom);
            return model;
        } catch (ModelBuildingException e) {
            for (ModelProblem problem : e.getProblems()) {
                if (problem.getSeverity() != ModelProblem.Severity.WARNING) {
                    problems.add(problem(pom, problem.getMessage()));
                }
            }
            if (e.getProblems().isEmpty()) {
                problems.add(problem(pom, e.getMessage()));
            }
            return null;
        }
    }

    private static Map<String, Object> problem(File pom, String message) {
        Map<String, Object> problem = new LinkedHashMap<>();
        problem.put("pom", pom.getPath());
        problem.put("message", message == null ? "" : message);
        return problem;
    }

    private Map<String, Object> module(Model model) {
        File pom = model.getPomFile();
        List<Map<String, Object>> problems = new ArrayList<>();
        Map<String, Object> module = new LinkedHashMap<>();
        module.put("pom", pom.getPath());
        module.put("groupId", model.getGroupId());
        module.put("artifactId", model.getArtifactId());
        module.put("version", model.getVersion());
        module.put("packaging", model.getPackaging());
        if (model.getName() != null) {
            module.put("name", model.getName());
        }
        module.put("build", build(model.getBuild()));
        module.put("compiler", compiler(model));
        module.put("dependencies", "pom".equals(model.getPackaging()) && model.getDependencies().isEmpty()
                ? List.of()
                : dependencies(model, problems));
        module.put("problems", problems);
        return module;
    }

    private static Map<String, Object> build(Build build) {
        Map<String, Object> out = new LinkedHashMap<>();
        if (build == null) {
            return out;
        }
        out.put("sourceDirectory", build.getSourceDirectory());
        out.put("testSourceDirectory", build.getTestSourceDirectory());
        out.put("outputDirectory", build.getOutputDirectory());
        out.put("testOutputDirectory", build.getTestOutputDirectory());
        out.put("directory", build.getDirectory());
        out.put("resources", folders(build.getResources()));
        out.put("testResources", folders(build.getTestResources()));
        return out;
    }

    private static List<Object> folders(List<Resource> resources) {
        List<Object> out = new ArrayList<>();
        for (Resource resource : resources) {
            if (resource.getDirectory() != null) {
                out.add(resource.getDirectory());
            }
        }
        return out;
    }

    /** The compiler's release, source and target: its configuration, else the properties. */
    private static Map<String, Object> compiler(Model model) {
        Map<String, Object> out = new LinkedHashMap<>();
        Properties properties = model.getProperties();
        for (String name : List.of("release", "source", "target")) {
            String value = properties.getProperty("maven.compiler." + name);
            if (value != null && !value.isBlank()) {
                out.put(name, value.trim());
            }
        }
        if (model.getBuild() == null) {
            return out;
        }
        for (Plugin plugin : model.getBuild().getPlugins()) {
            if ("maven-compiler-plugin".equals(plugin.getArtifactId())
                    && plugin.getConfiguration() instanceof Xpp3Dom configuration) {
                for (String name : List.of("release", "source", "target")) {
                    Xpp3Dom child = configuration.getChild(name);
                    if (child != null && child.getValue() != null && !child.getValue().isBlank()) {
                        out.put(name, child.getValue().trim());
                    }
                }
            }
        }
        return out;
    }

    /** The module's dependencies, transitive ones included, as Maven resolves them. */
    private List<Object> dependencies(Model model, List<Map<String, Object>> problems) {
        ArtifactTypeRegistry types = session.getArtifactTypeRegistry();
        CollectRequest collect = new CollectRequest();
        collect.setRootArtifact(new DefaultArtifact(
                model.getGroupId(), model.getArtifactId(), "", "pom", model.getVersion()));
        for (org.apache.maven.model.Dependency dependency : model.getDependencies()) {
            collect.addDependency(dependency(dependency, types));
        }
        if (model.getDependencyManagement() != null) {
            for (org.apache.maven.model.Dependency managed :
                    model.getDependencyManagement().getDependencies()) {
                collect.addManagedDependency(dependency(managed, types));
            }
        }
        Resolver resolver = new Resolver(system, session, reactor, repositories);
        for (org.apache.maven.model.Repository repository : model.getRepositories()) {
            resolver.addRepository(repository);
        }
        collect.setRepositories(resolver.repositories());
        DependencyResult result;
        try {
            result = system.resolveDependencies(session, new DependencyRequest(collect, null));
        } catch (DependencyResolutionException e) {
            result = e.getResult();
            problems.add(problem(model.getPomFile(), e.getMessage()));
        }
        List<Object> out = new ArrayList<>();
        if (result == null || result.getRoot() == null) {
            return out;
        }
        PreorderNodeListGenerator nodes = new PreorderNodeListGenerator();
        result.getRoot().accept(nodes);
        for (DependencyNode node : nodes.getNodes()) {
            Dependency dependency = node.getDependency();
            if (dependency == null) {
                continue;
            }
            Artifact artifact = dependency.getArtifact();
            Map<String, Object> entry = new LinkedHashMap<>();
            entry.put("groupId", artifact.getGroupId());
            entry.put("artifactId", artifact.getArtifactId());
            entry.put("version", artifact.getBaseVersion());
            entry.put("classifier", artifact.getClassifier());
            entry.put("extension", artifact.getExtension());
            entry.put("scope", dependency.getScope());
            entry.put("optional", dependency.isOptional());
            File file = artifact.getFile();
            if (file != null) {
                entry.put("file", file.getPath());
            }
            out.add(entry);
        }
        return out;
    }

    /** A dependency of a POM as the resolver takes it, its type turned into extension and classifier. */
    private static Dependency dependency(
            org.apache.maven.model.Dependency dependency, ArtifactTypeRegistry types) {
        ArtifactType type = types.get(dependency.getType());
        if (type == null) {
            type = new DefaultArtifactType(dependency.getType());
        }
        Map<String, String> properties = null;
        String systemPath = dependency.getSystemPath();
        if (systemPath != null && !systemPath.isEmpty()) {
            properties = Map.of(ArtifactProperties.LOCAL_PATH, systemPath);
        }
        Artifact artifact = new DefaultArtifact(
                dependency.getGroupId(),
                dependency.getArtifactId(),
                dependency.getClassifier(),
                null,
                dependency.getVersion(),
                properties,
                type);
        List<Exclusion> exclusions = new ArrayList<>();
        for (org.apache.maven.model.Exclusion exclusion : dependency.getExclusions()) {
            exclusions.add(new Exclusion(exclusion.getGroupId(), exclusion.getArtifactId(), "*", "*"));
        }
        Boolean optional = dependency.getOptional() == null ? null : dependency.isOptional();
        return new Dependency(artifact, dependency.getScope(), optional, exclusions);
    }
}
