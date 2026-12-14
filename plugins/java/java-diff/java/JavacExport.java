/*
 * Exports what javac resolves in Java sources, for the differential tests of DevForge's Java
 * semantics. Run it with the source launcher of a JDK 21 or later:
 *
 *   java --add-exports jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED JavacExport.java \
 *       <out> [javac options] -- <file.java | @list>...
 *
 * Each line of <out> is one fact, tab separated: file, kind, key, value. Offsets are UTF-8 byte
 * offsets into the file.
 *
 * - decl: the types of a declaration, keyed by the binary name of its class and what it is:
 *   `a.B#extends.0`, `a.B#implements.1`, `a.B#T.bound.0`, `a.B#field`,
 *   `a.B#name@ordinal.return`, `.param.i`, `.throws.i`, `.T.bound.i` (the ordinal counts the
 *   methods of the name declared before it; a constructor is `<init>`).
 * - ltype: the declared type of a local variable, a lambda's or catch's parameter or a pattern's
 *   binding, keyed by where its name is.
 * - name: what a simple name in an expression stands for, keyed by where it is: where the name
 *   of the variable it uses is declared, or `outside` for a field.
 *
 * A type is written with binary names and its own type arguments: `java.util.Map$Entry<K,V>`,
 * `int[]`, `? extends T`, `A&B`. A value of `?` says javac's answer is not comparable (an
 * erroneous type, a local or anonymous class, a union).
 */

import com.sun.source.tree.ClassTree;
import com.sun.source.tree.CompilationUnitTree;
import com.sun.source.tree.IdentifierTree;
import com.sun.source.tree.MethodTree;
import com.sun.source.tree.Tree;
import com.sun.source.tree.TypeParameterTree;
import com.sun.source.tree.VariableTree;
import com.sun.source.util.JavacTask;
import com.sun.source.util.SourcePositions;
import com.sun.source.util.TreePath;
import com.sun.source.util.TreePathScanner;
import com.sun.source.util.Trees;
import com.sun.tools.javac.tree.JCTree;

import java.io.IOException;
import java.io.Writer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;

import javax.lang.model.element.Element;
import javax.lang.model.element.ElementKind;
import javax.lang.model.element.ExecutableElement;
import javax.lang.model.element.NestingKind;
import javax.lang.model.element.RecordComponentElement;
import javax.lang.model.element.TypeElement;
import javax.lang.model.element.TypeParameterElement;
import javax.lang.model.element.VariableElement;
import javax.lang.model.type.ArrayType;
import javax.lang.model.type.DeclaredType;
import javax.lang.model.type.IntersectionType;
import javax.lang.model.type.TypeMirror;
import javax.lang.model.type.TypeVariable;
import javax.lang.model.type.WildcardType;
import javax.lang.model.util.Elements;
import javax.tools.Diagnostic;
import javax.tools.DiagnosticCollector;
import javax.tools.JavaCompiler;
import javax.tools.JavaFileObject;
import javax.tools.StandardJavaFileManager;
import javax.tools.ToolProvider;

public final class JavacExport {
    /** What javac's answer is when it cannot be compared. */
    static final String SKIP = "?";

    static final Set<ElementKind> LOCALS = Set.of(
            ElementKind.LOCAL_VARIABLE,
            ElementKind.PARAMETER,
            ElementKind.EXCEPTION_PARAMETER,
            ElementKind.RESOURCE_VARIABLE,
            ElementKind.BINDING_VARIABLE);

    public static void main(String[] args) throws IOException {
        if (args.length < 2) {
            System.err.println("usage: JavacExport <out> [javac options] -- <file.java | @list>...");
            System.exit(2);
        }
        Path out = Path.of(args[0]);
        List<String> options = new ArrayList<>();
        List<Path> files = new ArrayList<>();
        boolean inFiles = false;
        for (int i = 1; i < args.length; i++) {
            String arg = args[i];
            if (!inFiles && arg.equals("--")) {
                inFiles = true;
            } else if (!inFiles) {
                options.add(arg);
            } else if (arg.startsWith("@")) {
                for (String line : Files.readAllLines(Path.of(arg.substring(1)))) {
                    if (!line.isBlank()) {
                        files.add(Path.of(line.strip()));
                    }
                }
            } else {
                files.add(Path.of(arg));
            }
        }
        options.addAll(List.of(
                "-proc:none",
                "-implicit:none",
                "-Xlint:none",
                "-nowarn",
                "-XDshould-stop.ifError=FLOW",
                "-XDshould-stop.ifNoError=FLOW"));

        JavaCompiler compiler = ToolProvider.getSystemJavaCompiler();
        DiagnosticCollector<JavaFileObject> diagnostics = new DiagnosticCollector<>();
        int errors = 0;
        try (StandardJavaFileManager manager =
                        compiler.getStandardFileManager(diagnostics, null, StandardCharsets.UTF_8);
                Writer writer = Files.newBufferedWriter(out, StandardCharsets.UTF_8)) {
            JavacTask task = (JavacTask) compiler.getTask(
                    null, manager, diagnostics, options, null,
                    manager.getJavaFileObjectsFromPaths(files));
            Iterable<? extends CompilationUnitTree> units = task.parse();
            task.analyze();
            Trees trees = Trees.instance(task);
            Elements elements = task.getElements();
            for (CompilationUnitTree unit : units) {
                Scan scan = new Scan(unit, trees, elements);
                scan.scan(unit, null);
                scan.finish();
                for (String fact : scan.facts) {
                    writer.write(fact);
                    writer.write('\n');
                }
            }
            for (Diagnostic<? extends JavaFileObject> diagnostic : diagnostics.getDiagnostics()) {
                if (diagnostic.getKind() == Diagnostic.Kind.ERROR) {
                    errors++;
                    if (errors <= 20) {
                        System.err.println(diagnostic);
                    }
                }
            }
        }
        System.err.println("javac errors: " + errors);
    }

    static final class Scan extends TreePathScanner<Void, Void> {
        final CompilationUnitTree unit;
        final Trees trees;
        final Elements elements;
        final SourcePositions positions;
        final String file;
        final String text;
        /** The UTF-8 offset of each char offset. */
        final int[] bytes;
        final List<String> facts = new ArrayList<>();
        /** Where the name of each local variable is declared. */
        final Map<Element, Integer> declared = new HashMap<>();
        /** Each use of a local variable: where, and which. */
        final List<Map.Entry<Integer, Element>> uses = new ArrayList<>();

        Scan(CompilationUnitTree unit, Trees trees, Elements elements) throws IOException {
            this.unit = unit;
            this.trees = trees;
            this.elements = elements;
            this.positions = trees.getSourcePositions();
            this.file = Path.of(unit.getSourceFile().toUri()).toString();
            this.text = unit.getSourceFile().getCharContent(true).toString();
            this.bytes = new int[text.length() + 1];
            for (int i = 0; i < text.length(); i++) {
                char c = text.charAt(i);
                int width = c < 0x80 ? 1 : c < 0x800 || Character.isSurrogate(c) ? 2 : 3;
                bytes[i + 1] = bytes[i] + width;
            }
        }

        void fact(String kind, String key, String value) {
            facts.add(file + '\t' + kind + '\t' + key + '\t' + value);
        }

        void type(String kind, String key, TypeMirror type) {
            String written = render(type);
            fact(kind, key, written == null ? SKIP : written);
        }

        /** Whether `name` is written at char offset `at`. */
        boolean written(long at, CharSequence name) {
            return at >= 0 && at + name.length() <= text.length()
                    && text.startsWith(name.toString(), (int) at);
        }

        void finish() {
            for (Map.Entry<Integer, Element> use : uses) {
                Integer at = declared.get(use.getValue());
                // An implicit variable (a compact constructor's parameter) is declared nowhere.
                fact("name", Integer.toString(bytes[use.getKey()]),
                        at == null ? SKIP : Integer.toString(bytes[at]));
            }
        }

        @Override
        public Void visitClass(ClassTree node, Void unused) {
            Element element = trees.getElement(getCurrentPath());
            if (element instanceof TypeElement type && !local(type)) {
                declaration(node, type);
            }
            return super.visitClass(node, unused);
        }

        void declaration(ClassTree node, TypeElement type) {
            String binary = elements.getBinaryName(type).toString();
            switch (type.getKind()) {
                case CLASS -> {
                    if (node.getExtendsClause() != null) {
                        type("decl", binary + "#extends.0", type.getSuperclass());
                    }
                    interfaces(binary + "#implements.", type);
                }
                case INTERFACE -> interfaces(binary + "#extends.", type);
                case ENUM, RECORD -> interfaces(binary + "#implements.", type);
                default -> {
                }
            }
            bounds(binary + "#", node.getTypeParameters(), type.getTypeParameters());
            for (RecordComponentElement component : type.getRecordComponents()) {
                type("decl", binary + "#" + component.getSimpleName(), component.asType());
            }
            Map<String, Integer> ordinals = new HashMap<>();
            for (Tree member : node.getMembers()) {
                Element found = trees.getElement(new TreePath(getCurrentPath(), member));
                if (found == null || elements.getOrigin(found) != Elements.Origin.EXPLICIT) {
                    continue;
                }
                if (member instanceof MethodTree method && found instanceof ExecutableElement executable) {
                    boolean constructor = executable.getKind() == ElementKind.CONSTRUCTOR;
                    String name = constructor ? "<init>" : executable.getSimpleName().toString();
                    int ordinal = ordinals.merge(name, 1, Integer::sum) - 1;
                    String key = binary + "#" + name + "@" + ordinal;
                    if (!constructor) {
                        type("decl", key + ".return", executable.getReturnType());
                    }
                    List<? extends VariableElement> parameters = executable.getParameters();
                    // A compact constructor's parameters are implicit, but declared all the same.
                    for (int i = 0; i < parameters.size(); i++) {
                        type("decl", key + ".param." + i, parameters.get(i).asType());
                    }
                    List<? extends TypeMirror> thrown = executable.getThrownTypes();
                    for (int i = 0; i < thrown.size(); i++) {
                        type("decl", key + ".throws." + i, thrown.get(i));
                    }
                    bounds(key + ".", method.getTypeParameters(), executable.getTypeParameters());
                } else if (member instanceof VariableTree && found instanceof VariableElement field
                        && (field.getKind() == ElementKind.FIELD || field.getKind() == ElementKind.ENUM_CONSTANT)
                        && !component(type, field)) {
                    type("decl", binary + "#" + field.getSimpleName(), field.asType());
                }
            }
        }

        void interfaces(String prefix, TypeElement type) {
            List<? extends TypeMirror> interfaces = type.getInterfaces();
            for (int i = 0; i < interfaces.size(); i++) {
                type("decl", prefix + i, interfaces.get(i));
            }
        }

        /** The bounds of the type parameters that have any written. */
        void bounds(String prefix, List<? extends TypeParameterTree> written,
                List<? extends TypeParameterElement> parameters) {
            for (int i = 0; i < written.size() && i < parameters.size(); i++) {
                if (written.get(i).getBounds().isEmpty()) {
                    continue;
                }
                TypeParameterElement parameter = parameters.get(i);
                List<? extends TypeMirror> bounds = parameter.getBounds();
                for (int j = 0; j < bounds.size(); j++) {
                    type("decl", prefix + parameter.getSimpleName() + ".bound." + j, bounds.get(j));
                }
            }
        }

        /** Whether `field` is the field a record component makes. */
        static boolean component(TypeElement type, VariableElement field) {
            return type.getRecordComponents().stream()
                    .anyMatch(c -> c.getSimpleName().equals(field.getSimpleName()))
                    && !field.getModifiers().contains(javax.lang.model.element.Modifier.STATIC);
        }

        @Override
        public Void visitVariable(VariableTree node, Void unused) {
            Element element = trees.getElement(getCurrentPath());
            if (element != null && LOCALS.contains(element.getKind())) {
                int at = ((JCTree) node).pos;
                if (written(at, node.getName())) {
                    declared.put(element, at);
                    Tree parent = getCurrentPath().getParentPath().getLeaf();
                    if (!(parent instanceof MethodTree) && explicit(node, at, parent)) {
                        type("ltype", Integer.toString(bytes[at]), element.asType());
                    }
                }
            }
            return super.visitVariable(node, unused);
        }

        /** Whether a variable's type is written in the source, not `var` or left to inference. */
        boolean explicit(VariableTree node, int at, Tree parent) {
            if (parent instanceof JCTree.JCLambda lambda
                    && lambda.paramKind == JCTree.JCLambda.ParameterKind.IMPLICIT) {
                return false;
            }
            Tree type = node.getType();
            if (type == null) {
                return false;
            }
            long start = positions.getStartPosition(unit, type);
            if (start < 0 || start >= at) {
                return false;
            }
            return !(written(start, "var") && start + 3 < text.length()
                    && !Character.isJavaIdentifierPart(text.charAt((int) start + 3)));
        }

        @Override
        public Void visitIdentifier(IdentifierTree node, Void unused) {
            Element element = trees.getElement(getCurrentPath());
            long at = positions.getStartPosition(unit, node);
            if (element instanceof VariableElement && written(at, node.getName())) {
                if (LOCALS.contains(element.getKind())) {
                    uses.add(Map.entry((int) at, element));
                } else {
                    fact("name", Integer.toString(bytes[(int) at]), "outside");
                }
            }
            return super.visitIdentifier(node, unused);
        }
    }

    /** Whether `type` is a local or anonymous class, or a member of one. */
    static boolean local(TypeElement type) {
        for (Element at = type; at instanceof TypeElement t; at = t.getEnclosingElement()) {
            if (t.getNestingKind() == NestingKind.LOCAL || t.getNestingKind() == NestingKind.ANONYMOUS) {
                return true;
            }
        }
        return false;
    }

    /** A type as the facts write it; null when it cannot be compared. */
    static String render(TypeMirror type) {
        switch (type.getKind()) {
            case BOOLEAN, BYTE, SHORT, CHAR, INT, LONG, FLOAT, DOUBLE, VOID -> {
                return type.getKind().name().toLowerCase(java.util.Locale.ROOT);
            }
            case ARRAY -> {
                String component = render(((ArrayType) type).getComponentType());
                return component == null ? null : component + "[]";
            }
            case DECLARED -> {
                DeclaredType declared = (DeclaredType) type;
                TypeElement element = (TypeElement) declared.asElement();
                if (local(element)) {
                    return null;
                }
                StringBuilder out = new StringBuilder(binary(element));
                List<? extends TypeMirror> arguments = declared.getTypeArguments();
                if (!arguments.isEmpty()) {
                    out.append('<');
                    for (int i = 0; i < arguments.size(); i++) {
                        String argument = render(arguments.get(i));
                        if (argument == null) {
                            return null;
                        }
                        out.append(i == 0 ? "" : ",").append(argument);
                    }
                    out.append('>');
                }
                return out.toString();
            }
            case TYPEVAR -> {
                return ((TypeVariable) type).asElement().getSimpleName().toString();
            }
            case WILDCARD -> {
                WildcardType wildcard = (WildcardType) type;
                if (wildcard.getExtendsBound() != null) {
                    String bound = render(wildcard.getExtendsBound());
                    return bound == null ? null : "? extends " + bound;
                }
                if (wildcard.getSuperBound() != null) {
                    String bound = render(wildcard.getSuperBound());
                    return bound == null ? null : "? super " + bound;
                }
                return "?";
            }
            case INTERSECTION -> {
                StringBuilder out = new StringBuilder();
                for (TypeMirror bound : ((IntersectionType) type).getBounds()) {
                    String written = render(bound);
                    if (written == null) {
                        return null;
                    }
                    out.append(out.isEmpty() ? "" : "&").append(written);
                }
                return out.toString();
            }
            default -> {
                return null;
            }
        }
    }

    /** The binary name of a class: its package, then its enclosing classes, `$` separated. */
    static String binary(TypeElement element) {
        Element outer = element.getEnclosingElement();
        if (outer instanceof TypeElement enclosing) {
            return binary(enclosing) + "$" + element.getSimpleName();
        }
        return element.getQualifiedName().toString();
    }
}
