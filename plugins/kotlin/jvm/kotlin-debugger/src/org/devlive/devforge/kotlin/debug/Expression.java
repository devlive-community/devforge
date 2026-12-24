package org.devlive.devforge.kotlin.debug;

import com.sun.jdi.ArrayReference;
import com.sun.jdi.CharValue;
import com.sun.jdi.DoubleValue;
import com.sun.jdi.Field;
import com.sun.jdi.FloatValue;
import com.sun.jdi.LongValue;
import com.sun.jdi.Method;
import com.sun.jdi.ObjectReference;
import com.sun.jdi.PrimitiveValue;
import com.sun.jdi.ReferenceType;
import com.sun.jdi.StringReference;
import com.sun.jdi.ThreadReference;
import com.sun.jdi.Value;
import com.sun.jdi.VirtualMachine;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;

/**
 * The part of Kotlin's expressions that needs no compiler: names, properties, calls of members,
 * indexes, literals, arithmetic, comparisons and logic. Extension functions, lambdas and
 * constructors are not in it.
 */
final class Expression {
    /** What a name means where the program stopped. */
    static final class Place {
        final ThreadReference thread;
        final Map<String, Value> locals;
        /** The type whose code it stopped in: its static fields are the file's own properties. */
        final ReferenceType type;

        Place(ThreadReference thread, Map<String, Value> locals, ReferenceType type) {
            this.thread = thread;
            this.locals = locals;
            this.type = type;
        }
    }

    private static final String[] SIGNS = {
        "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "?.", "?:", "!!",
        "<", ">", "+", "-", "*", "/", "%", "!", ".", ",", "(", ")", "[", "]",
    };

    private final Place place;
    private final VirtualMachine vm;
    private final List<String> tokens;
    private int at;
    /** Whether what is read is not worked out, as the right side of {@code false && …}. */
    private int skipping;

    private Expression(String text, Place place) {
        this.place = place;
        this.vm = place.thread.virtualMachine();
        this.tokens = tokens(text);
    }

    static Value evaluate(String text, Place place) throws Exception {
        Expression expression = new Expression(text, place);
        Value value = expression.or();
        if (expression.at < expression.tokens.size()) {
            throw new IllegalArgumentException("not understood: " + expression.tokens.get(expression.at));
        }
        return value;
    }

    /** Names and numbers as they are; texts begin with a quote and are unescaped. */
    static List<String> tokens(String text) {
        List<String> found = new ArrayList<>();
        int i = 0;
        outer:
        while (i < text.length()) {
            char c = text.charAt(i);
            if (Character.isWhitespace(c)) {
                i++;
            } else if (Character.isJavaIdentifierStart(c)) {
                int start = i;
                while (i < text.length() && Character.isJavaIdentifierPart(text.charAt(i))) {
                    i++;
                }
                // `this@Outer`
                if (text.startsWith("this@", start) && i == start + 4) {
                    i++;
                    while (i < text.length() && Character.isJavaIdentifierPart(text.charAt(i))) {
                        i++;
                    }
                }
                found.add(text.substring(start, i));
            } else if (Character.isDigit(c)) {
                int start = i;
                while (i < text.length()
                        && (Character.isLetterOrDigit(text.charAt(i))
                                || text.charAt(i) == '_'
                                || text.charAt(i) == '.'
                                        && i + 1 < text.length()
                                        && Character.isDigit(text.charAt(i + 1)))) {
                    i++;
                }
                found.add(text.substring(start, i).replace("_", ""));
            } else if (c == '`') {
                int end = text.indexOf('`', i + 1);
                if (end < 0) {
                    throw new IllegalArgumentException("not closed: `");
                }
                found.add(text.substring(i + 1, end));
                i = end + 1;
            } else if (c == '"' || c == '\'') {
                StringBuilder held = new StringBuilder().append(c);
                for (i++; ; i++) {
                    if (i >= text.length()) {
                        throw new IllegalArgumentException("not closed: " + c);
                    }
                    char next = text.charAt(i);
                    if (next == c) {
                        i++;
                        break;
                    }
                    if (next == '$' && c == '"') {
                        throw new IllegalArgumentException("not understood: $");
                    }
                    if (next == '\\' && i + 1 < text.length()) {
                        next = text.charAt(++i);
                        int known = "ntrb".indexOf(next);
                        next = known < 0 ? next : "\n\t\r\b".charAt(known);
                    }
                    held.append(next);
                }
                found.add(held.toString());
            } else {
                for (String sign : SIGNS) {
                    if (text.startsWith(sign, i)) {
                        found.add(sign);
                        i += sign.length();
                        continue outer;
                    }
                }
                throw new IllegalArgumentException("not understood: " + c);
            }
        }
        return found;
    }

    private String peek() {
        return at < tokens.size() ? tokens.get(at) : "";
    }

    private boolean take(String sign) {
        if (peek().equals(sign)) {
            at++;
            return true;
        }
        return false;
    }

    private void expect(String sign) {
        if (!take(sign)) {
            throw new IllegalArgumentException("expected " + sign);
        }
    }

    private interface Part {
        Value read() throws Exception;
    }

    /** Reads a part without working it out, unless {@code wanted}. */
    private Value only(boolean wanted, Part part) throws Exception {
        if (wanted) {
            return part.read();
        }
        skipping++;
        try {
            return part.read();
        } finally {
            skipping--;
        }
    }

    private Value or() throws Exception {
        Value left = and();
        while (take("||")) {
            boolean done = skipping > 0 || Values.truth(left);
            Value right = only(!done, this::and);
            left = skipping > 0 ? null : vm.mirrorOf(done || Values.truth(right));
        }
        return left;
    }

    private Value and() throws Exception {
        Value left = equality();
        while (take("&&")) {
            boolean goOn = skipping == 0 && Values.truth(left);
            Value right = only(goOn, this::equality);
            left = skipping > 0 ? null : vm.mirrorOf(goOn && Values.truth(right));
        }
        return left;
    }

    private Value equality() throws Exception {
        Value left = comparison();
        while (true) {
            String sign = peek();
            if (!sign.equals("==") && !sign.equals("!=") && !sign.equals("===") && !sign.equals("!==")) {
                return left;
            }
            at++;
            Value right = comparison();
            if (skipping == 0) {
                boolean same = sign.length() == 3 ? same(left, right) : equal(left, right);
                left = vm.mirrorOf(same != sign.startsWith("!"));
            }
        }
    }

    private static boolean same(Value left, Value right) {
        return left == null ? right == null : left.equals(right);
    }

    private boolean equal(Value a, Value b) throws Exception {
        Value left = Values.unboxed(a);
        Value right = Values.unboxed(b);
        if (left == null || right == null) {
            return left == right;
        }
        if (left instanceof StringReference && right instanceof StringReference) {
            return ((StringReference) left).value().equals(((StringReference) right).value());
        }
        if (number(left) && number(right)) {
            return compare(left, right) == 0;
        }
        if (left instanceof ObjectReference && right instanceof ObjectReference && !left.equals(right)) {
            Value told = Values.call(
                    (ObjectReference) left, "equals", "(Ljava/lang/Object;)Z", place.thread, List.of(right));
            return Values.truth(told);
        }
        return left.equals(right);
    }

    private Value comparison() throws Exception {
        Value left = otherwise();
        while (true) {
            String sign = peek();
            if (!sign.equals("<") && !sign.equals(">") && !sign.equals("<=") && !sign.equals(">=")) {
                return left;
            }
            at++;
            Value right = otherwise();
            if (skipping == 0) {
                int order = compare(Values.unboxed(left), Values.unboxed(right));
                boolean holds = sign.startsWith("<") ? order < 0 : order > 0;
                left = vm.mirrorOf(holds || sign.length() == 2 && order == 0);
            }
        }
    }

    private Value otherwise() throws Exception {
        Value left = sum();
        while (take("?:")) {
            Value kept = left;
            Value right = only(skipping == 0 && kept == null, this::sum);
            left = kept == null ? right : kept;
        }
        return left;
    }

    private static boolean number(Value value) {
        return Values.whole(value) || value instanceof FloatValue || value instanceof DoubleValue;
    }

    private static int compare(Value left, Value right) {
        if (left instanceof StringReference && right instanceof StringReference) {
            return ((StringReference) left).value().compareTo(((StringReference) right).value());
        }
        if (left instanceof CharValue && right instanceof CharValue) {
            return Character.compare(((CharValue) left).value(), ((CharValue) right).value());
        }
        if (!number(left) || !number(right)) {
            throw new IllegalArgumentException("cannot be compared");
        }
        PrimitiveValue a = (PrimitiveValue) left;
        PrimitiveValue b = (PrimitiveValue) right;
        return Values.whole(a) && Values.whole(b)
                ? Long.compare(a.longValue(), b.longValue())
                : Double.compare(a.doubleValue(), b.doubleValue());
    }

    private Value sum() throws Exception {
        Value left = product();
        while (peek().equals("+") || peek().equals("-")) {
            char sign = tokens.get(at++).charAt(0);
            Value right = product();
            left = skipping > 0 ? null : work(sign, left, right);
        }
        return left;
    }

    private Value product() throws Exception {
        Value left = unary();
        while (peek().equals("*") || peek().equals("/") || peek().equals("%")) {
            char sign = tokens.get(at++).charAt(0);
            Value right = unary();
            left = skipping > 0 ? null : work(sign, left, right);
        }
        return left;
    }

    private Value work(char sign, Value first, Value second) throws Exception {
        Value left = Values.unboxed(first);
        Value right = Values.unboxed(second);
        if (sign == '+' && left instanceof StringReference) {
            return vm.mirrorOf(((StringReference) left).value() + text(right));
        }
        if (!number(left) || !number(right)) {
            throw new IllegalArgumentException("not numbers");
        }
        PrimitiveValue a = (PrimitiveValue) left;
        PrimitiveValue b = (PrimitiveValue) right;
        if (Values.whole(a) && Values.whole(b)) {
            long x = a.longValue();
            long y = b.longValue();
            long result = sign == '+' ? x + y : sign == '-' ? x - y : sign == '*' ? x * y : sign == '/' ? x / y : x % y;
            boolean wide = a instanceof LongValue || b instanceof LongValue;
            return wide ? vm.mirrorOf(result) : vm.mirrorOf((int) result);
        }
        double x = a.doubleValue();
        double y = b.doubleValue();
        double result = sign == '+' ? x + y : sign == '-' ? x - y : sign == '*' ? x * y : sign == '/' ? x / y : x % y;
        boolean wide = a instanceof DoubleValue || b instanceof DoubleValue;
        return wide ? vm.mirrorOf(result) : vm.mirrorOf((float) result);
    }

    /** What the program makes of {@code value} in a text. */
    String text(Value value) throws Exception {
        if (value instanceof StringReference) {
            return ((StringReference) value).value();
        }
        if (value instanceof ObjectReference) {
            Value told = Values.call(
                    (ObjectReference) value, "toString", "()Ljava/lang/String;", place.thread, List.of());
            return told == null ? "null" : ((StringReference) told).value();
        }
        return String.valueOf(value);
    }

    /** {@code value} in a text of the place's. */
    static String text(Value value, Place place) throws Exception {
        return new Expression("", place).text(value);
    }

    private Value unary() throws Exception {
        if (take("!")) {
            Value value = unary();
            return skipping > 0 ? null : vm.mirrorOf(!Values.truth(value));
        }
        if (take("-")) {
            Value value = unary();
            return skipping > 0 ? null : work('-', vm.mirrorOf(0), value);
        }
        return member();
    }

    private Value member() throws Exception {
        Value value = primary();
        while (true) {
            if (take("!!")) {
                if (skipping == 0 && value == null) {
                    throw new IllegalArgumentException("null");
                }
            } else if (take("[")) {
                Value index = or();
                expect("]");
                value = skipping > 0 ? null : item(value, index);
            } else if (peek().equals(".") || peek().equals("?.")) {
                boolean safe = tokens.get(at++).equals("?.");
                String name = name();
                boolean called = peek().equals("(");
                boolean none = safe && value == null;
                if (none) {
                    skipping++;
                }
                try {
                    List<Value> args = called ? arguments() : null;
                    value = skipping > 0 ? null : called ? call(object(value, name), name, args) : property(value, name);
                } finally {
                    if (none) {
                        skipping--;
                    }
                }
            } else {
                return value;
            }
        }
    }

    private String name() {
        String name = peek();
        if (name.isEmpty() || !Character.isJavaIdentifierStart(name.charAt(0))) {
            throw new IllegalArgumentException("expected a name");
        }
        at++;
        return name;
    }

    private List<Value> arguments() throws Exception {
        expect("(");
        List<Value> args = new ArrayList<>();
        if (take(")")) {
            return args;
        }
        do {
            args.add(or());
        } while (take(","));
        expect(")");
        return args;
    }

    private static ObjectReference object(Value value, String name) {
        if (value instanceof ObjectReference) {
            return (ObjectReference) value;
        }
        throw new IllegalArgumentException(value == null ? "null has no " + name : "no such member: " + name);
    }

    private Value item(Value of, Value index) throws Exception {
        Value plain = Values.unboxed(index);
        if (of instanceof ArrayReference) {
            return ((ArrayReference) of).getValue(((PrimitiveValue) plain).intValue());
        }
        if (of instanceof StringReference) {
            return vm.mirrorOf(((StringReference) of).value().charAt(((PrimitiveValue) plain).intValue()));
        }
        return call(object(of, "[]"), "get", List.of(index));
    }

    private Value property(Value of, String name) throws Exception {
        if (of instanceof ArrayReference && name.equals("size")) {
            return vm.mirrorOf(((ArrayReference) of).length());
        }
        ObjectReference object = object(of, name);
        String title = Character.toUpperCase(name.charAt(0)) + name.substring(1);
        for (String getter : new String[] {name.startsWith("is") ? name : "get" + title, name}) {
            for (Method method : object.referenceType().methodsByName(getter)) {
                boolean reads = method.argumentTypeNames().isEmpty() && !method.returnTypeName().equals("void");
                // `name()` is the property only of the JDK's own types: `size`, `length`, an enum's `name`.
                boolean own = !getter.equals(name) || name.startsWith("is") || method.declaringType().name().startsWith("java.");
                if (reads && own && !method.isStatic() && !method.isAbstract()) {
                    return Values.call(object, getter, method.signature(), place.thread, List.of());
                }
            }
        }
        Field field = Values.field(object, name);
        if (field == null) {
            throw new IllegalArgumentException("no such member: " + name);
        }
        return object.getValue(field);
    }

    /** Calls the member that takes {@code args}; numbers and the like are boxed where it wants objects. */
    private Value call(ObjectReference on, String name, List<Value> args) throws Exception {
        Exception refused = new IllegalArgumentException("no such member: " + name);
        for (Method method : on.referenceType().methodsByName(name)) {
            List<String> wanted = method.argumentTypeNames();
            if (method.isStatic() || method.isAbstract() || wanted.size() != args.size()) {
                continue;
            }
            List<Value> given = new ArrayList<>();
            for (int i = 0; i < args.size(); i++) {
                boolean primitive = wanted.get(i).indexOf('.') < 0 && !wanted.get(i).endsWith("]");
                given.add(primitive ? Values.unboxed(args.get(i)) : boxed(args.get(i)));
            }
            try {
                return on.invokeMethod(place.thread, method, given, ObjectReference.INVOKE_SINGLE_THREADED);
            } catch (com.sun.jdi.InvalidTypeException | IllegalArgumentException e) {
                refused = e;
            }
        }
        throw refused;
    }

    private Value boxed(Value value) throws Exception {
        if (!(value instanceof PrimitiveValue)) {
            return value;
        }
        String primitive = value.type().name();
        String box = primitive.equals("int")
                ? "Integer"
                : primitive.equals("char")
                        ? "Character"
                        : Character.toUpperCase(primitive.charAt(0)) + primitive.substring(1);
        com.sun.jdi.ClassType type = (com.sun.jdi.ClassType) vm.classesByName("java.lang." + box).get(0);
        String signature = "(" + value.type().signature() + ")Ljava/lang/" + box + ";";
        Method make = type.methodsByName("valueOf", signature).get(0);
        return type.invokeMethod(place.thread, make, List.of(value), ObjectReference.INVOKE_SINGLE_THREADED);
    }

    private Value primary() throws Exception {
        String token = peek();
        if (token.isEmpty()) {
            throw new IllegalArgumentException("the expression ends too early");
        }
        at++;
        char first = token.charAt(0);
        if (token.equals("(")) {
            Value value = or();
            expect(")");
            return value;
        }
        if (first == '"') {
            return vm.mirrorOf(token.substring(1));
        }
        if (first == '\'' && token.length() == 2) {
            return vm.mirrorOf(token.charAt(1));
        }
        if (Character.isDigit(first)) {
            return numeral(token);
        }
        if (!Character.isJavaIdentifierStart(first)) {
            throw new IllegalArgumentException("not understood: " + token);
        }
        switch (token) {
            case "null":
                return null;
            case "true":
            case "false":
                return vm.mirrorOf(token.equals("true"));
            default:
        }
        if (peek().equals("(")) {
            List<Value> args = arguments();
            return skipping > 0 ? null : call(object(place.locals.get("this"), token), token, args);
        }
        return skipping > 0 ? null : named(token);
    }

    private Value numeral(String token) {
        String digits = token.toLowerCase();
        if (digits.startsWith("0x")) {
            return vm.mirrorOf(Integer.parseUnsignedInt(digits.substring(2), 16));
        }
        if (digits.endsWith("f")) {
            return vm.mirrorOf(Float.parseFloat(digits));
        }
        if (digits.contains(".") || digits.contains("e")) {
            return vm.mirrorOf(Double.parseDouble(digits));
        }
        if (digits.endsWith("l")) {
            return vm.mirrorOf(Long.parseLong(digits.substring(0, digits.length() - 1)));
        }
        long value = Long.parseLong(digits);
        return value == (int) value ? vm.mirrorOf((int) value) : vm.mirrorOf(value);
    }

    private Value named(String name) throws Exception {
        if (place.locals.containsKey(name)) {
            return place.locals.get(name);
        }
        // Then the object's properties, those of the ones around it, and the file's.
        for (Value holder = place.locals.get("this"); holder instanceof ObjectReference; ) {
            try {
                return property(holder, name);
            } catch (IllegalArgumentException e) {
                Field outer = Values.field((ObjectReference) holder, "this$0");
                holder = outer == null ? null : ((ObjectReference) holder).getValue(outer);
            }
        }
        Field own = place.type.fieldByName(name);
        if (own != null && own.isStatic()) {
            return place.type.getValue(own);
        }
        throw new IllegalArgumentException("not known here: " + name);
    }
}
