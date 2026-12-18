package org.devlive.devforge.maven.bridge;

import java.io.File;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Properties;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

import org.apache.maven.model.Build;
import org.apache.maven.model.Model;
import org.apache.maven.model.Plugin;
import org.apache.maven.model.PluginExecution;
import org.apache.maven.model.Profile;
import org.apache.maven.model.Resource;
import org.apache.maven.model.building.DefaultModelBuilder;
import org.apache.maven.model.building.DefaultModelBuilderFactory;
import org.apache.maven.model.building.DefaultModelBuildingRequest;
import org.apache.maven.model.building.ModelBuildingException;
import org.apache.maven.model.building.ModelBuildingRequest;
import org.apache.maven.model.building.ModelBuildingResult;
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
import org.eclipse.aether.util.graph.manager.DependencyManagerUtils;
import org.eclipse.aether.util.graph.transformer.ConflictResolver;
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
 * artifactId, version, classifier, extension, scope, optional, file?}], tree: [{groupId,
 * artifactId, version, classifier, extension, scope, optional, omitted?, managedFrom?,
 * children}], profiles: [{id,
 * active}], plugins: [{groupId, artifactId, version, goals}], problems: [..]}]}}; a module whose
 * POM could not be read is left out, with its problems in {@code problems}.
 *
 * <p>{@code dependencies} is the resolved list in Maven's order; {@code tree} is the same
 * dependencies as Maven reached them, at most {@value #TREE_LIMIT} nodes a module. A node Maven
 * left out has {@code omitted}, the version it kept instead (the same one for a duplicate), and
 * no children; {@code managedFrom} is the version a node asked for before dependency management
 * changed it.
 */
final class Importer {
    private static final String CENTRAL = "https://repo.maven.apache.org/maven2";
    /** The most nodes of a module's dependency tree. */
    static final int TREE_LIMIT = 5000;

    private final Request request;
    private final Call call;
    private final RepositorySystem system;
    private final DefaultRepositorySystemSession session;
    private final Reactor reactor = new Reactor();
    private final List<RemoteRepository> repositories;
    private final Properties systemProperties = new Properties();
    private final Properties userProperties = new Properties();
    private final Map<String, Object> cache = new ConcurrentHashMap<>();
    /** The profiles of each module's own POM, by its POM file. */
    private final Map<File, List<Object>> profiles = new LinkedHashMap<>();

    Importer(Request request, Call call) {
        this.request = request;
        this.call = call;
        this.system = new RepositorySystemSupplier().get();
        this.session = MavenRepositorySystemUtils.newSession();
        session.setCache(new DefaultRepositoryCache());
        session.setLocalRepositoryManager(
                system.newLocalRepositoryManager(session, new LocalRepository(request.localRepository())));
        session.setOffline(request.offline());
        // Keep the versions conflicts left out, and the versions management replaced, for the
        // dependency analyzer.
        session.setConfigProperty(ConflictResolver.CONFIG_PROP_VERBOSE, Boolean.TRUE);
        session.setConfigProperty(DependencyManagerUtils.CONFIG_PROP_VERBOSE, Boolean.TRUE);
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
            ModelBuildingResult result = builder.build(building);
            Model model = result.getEffectiveModel();
            model.setPomFile(pom);
            profiles.put(pom, profiles(result));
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

    /** The profiles the module's own POM declares, and whether each is active. */
    private static List<Object> profiles(ModelBuildingResult result) {
        Set<String> active = new HashSet<>();
        List<String> ids = result.getModelIds();
        if (!ids.isEmpty()) {
            for (Profile profile : result.getActivePomProfiles(ids.get(0))) {
                active.add(profile.getId());
            }
        }
        List<Object> out = new ArrayList<>();
        for (Profile profile : result.getRawModel().getProfiles()) {
            Map<String, Object> entry = new LinkedHashMap<>();
            entry.put("id", profile.getId());
            entry.put("active", active.contains(profile.getId()));
            out.add(entry);
        }
        return out;
    }

    /** The build plugins of the effective model and the goals their executions run. */
    private static List<Object> plugins(Model model) {
        List<Object> out = new ArrayList<>();
        if (model.getBuild() == null) {
            return out;
        }
        for (Plugin plugin : model.getBuild().getPlugins()) {
            Set<String> goals = new LinkedHashSet<>();
            for (PluginExecution execution : plugin.getExecutions()) {
                goals.addAll(execution.getGoals());
            }
            Map<String, Object> entry = new LinkedHashMap<>();
            entry.put("groupId", plugin.getGroupId());
            entry.put("artifactId", plugin.getArtifactId());
            entry.put("version", plugin.getVersion() == null ? "" : plugin.getVersion());
            entry.put("goals", new ArrayList<>(goals));
            out.add(entry);
        }
        return out;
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
        List<Object> tree = new ArrayList<>();
        module.put("dependencies", "pom".equals(model.getPackaging()) && model.getDependencies().isEmpty()
                ? List.of()
                : dependencies(model, problems, tree));
        module.put("tree", tree);
        module.put("profiles", profiles.getOrDefault(pom, List.of()));
        module.put("plugins", plugins(model));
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
    private List<Object> dependencies(
            Model model, List<Map<String, Object>> problems, List<Object> tree) {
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
            result = system.resolveDependencies(
                    session, new DependencyRequest(collect, (node, parents) -> winner(node) == null));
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
            if (dependency == null || winner(node) != null) {
                continue;
            }
            Map<String, Object> entry = entry(dependency);
            File file = dependency.getArtifact().getFile();
            if (file != null) {
                entry.put("file", file.getPath());
            }
            out.add(entry);
        }
        int[] budget = {TREE_LIMIT};
        tree.addAll(children(result.getRoot(), budget));
        return out;
    }

    /** The node Maven kept instead of {@code node}, or null when it kept {@code node}. */
    private static DependencyNode winner(DependencyNode node) {
        return (DependencyNode) node.getData().get(ConflictResolver.NODE_DATA_WINNER);
    }

    private static Map<String, Object> entry(Dependency dependency) {
        Artifact artifact = dependency.getArtifact();
        Map<String, Object> entry = new LinkedHashMap<>();
        entry.put("groupId", artifact.getGroupId());
        entry.put("artifactId", artifact.getArtifactId());
        entry.put("version", artifact.getBaseVersion());
        entry.put("classifier", artifact.getClassifier());
        entry.put("extension", artifact.getExtension());
        entry.put("scope", dependency.getScope());
        entry.put("optional", dependency.isOptional());
        return entry;
    }

    /** The dependencies {@code node} brought in, while {@code budget} lasts. */
    private static List<Object> children(DependencyNode node, int[] budget) {
        List<Object> out = new ArrayList<>();
        for (DependencyNode child : node.getChildren()) {
            if (budget[0] <= 0) {
                break;
            }
            Dependency dependency = child.getDependency();
            if (dependency == null) {
                continue;
            }
            budget[0]--;
            Map<String, Object> entry = entry(dependency);
            DependencyNode winner = winner(child);
            if (winner != null && winner.getDependency() != null) {
                entry.put("omitted", winner.getDependency().getArtifact().getBaseVersion());
            }
            String managed = DependencyManagerUtils.getPremanagedVersion(child);
            if (managed != null && !managed.equals(dependency.getArtifact().getBaseVersion())) {
                entry.put("managedFrom", managed);
            }
            entry.put("children", children(child, budget));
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
