package org.devlive.devforge.kotlin.debug;

import com.sun.jdi.ArrayReference;
import com.sun.jdi.BooleanValue;
import com.sun.jdi.CharValue;
import com.sun.jdi.ClassType;
import com.sun.jdi.Field;
import com.sun.jdi.IntegerValue;
import com.sun.jdi.InterfaceType;
import com.sun.jdi.InvocationException;
import com.sun.jdi.LongValue;
import com.sun.jdi.Method;
import com.sun.jdi.ObjectReference;
import com.sun.jdi.PrimitiveValue;
import com.sun.jdi.ReferenceType;
import com.sun.jdi.StringReference;
import com.sun.jdi.ThreadReference;
import com.sun.jdi.Value;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The program's values, as they are shown. */
final class Values {
    /** Longer texts and lists are cut. */
    private static final int LONGEST = 10_000;

    private Values() {}

    @SuppressWarnings("unchecked")
    static Map<String, Object> map(Object value) {
        return value instanceof Map ? (Map<String, Object>) value : Map.of();
    }

    @SuppressWarnings("unchecked")
    static List<Object> list(Object value) {
        return value instanceof List ? (List<Object>) value : List.of();
    }

    static String reason(Throwable error) {
        if (error instanceof InvocationException) {
            return ((InvocationException) error).exception().referenceType().name();
        }
        String message = error.getMessage();
        return message == null ? error.getClass().getSimpleName() : message;
    }

    static String simple(String type) {
        // Arrays keep their brackets, inner classes their outer one.
        return type.substring(type.lastIndexOf('.') + 1).replace('$', '.');
    }

    /** What a value is, in Kotlin's words. */
    static String type(Value value) {
        if (value == null) {
            return "Nothing?";
        }
        String name = value.type().name();
        switch (name) {
            case "int":
            case "java.lang.Integer":
                return "Int";
            case "char":
            case "java.lang.Character":
                return "Char";
            case "boolean":
            case "byte":
            case "short":
            case "long":
            case "float":
            case "double":
                return Character.toUpperCase(name.charAt(0)) + name.substring(1);
            default:
                return simple(name);
        }
    }

    /** The primitive in a {@code java.lang.Integer} and the like, or the value itself. */
    static Value unboxed(Value value) {
        if (value instanceof ObjectReference && !(value instanceof StringReference)) {
            ReferenceType type = ((ObjectReference) value).referenceType();
            switch (type.name()) {
                case "java.lang.Integer":
                case "java.lang.Long":
                case "java.lang.Short":
                case "java.lang.Byte":
                case "java.lang.Character":
                case "java.lang.Boolean":
                case "java.lang.Float":
                case "java.lang.Double":
                    return ((ObjectReference) value).getValue(type.fieldByName("value"));
                default:
            }
        }
        return value;
    }

    static boolean is(Value value, String type) {
        if (!(value instanceof ObjectReference)) {
            return false;
        }
        ReferenceType of = ((ObjectReference) value).referenceType();
        if (!(of instanceof ClassType)) {
            return false;
        }
        for (ClassType c = (ClassType) of; c != null; c = c.superclass()) {
            if (c.name().equals(type)) {
                return true;
            }
        }
        for (InterfaceType i : ((ClassType) of).allInterfaces()) {
            if (i.name().equals(type)) {
                return true;
            }
        }
        return false;
    }

    static boolean hasChildren(Value value) {
        Value plain = unboxed(value);
        if (plain instanceof ArrayReference) {
            return ((ArrayReference) plain).length() > 0;
        }
        return plain instanceof ObjectReference && !(plain instanceof StringReference);
    }

    /** One line on {@code value}; {@code thread} runs the program's code where that is needed. */
    static String show(Value value, ThreadReference thread) {
        Value plain = unboxed(value);
        if (plain == null) {
            return "null";
        }
        if (plain instanceof StringReference) {
            return Json.write(cut(((StringReference) plain).value()));
        }
        if (plain instanceof CharValue) {
            return "'" + ((CharValue) plain).value() + "'";
        }
        if (plain instanceof PrimitiveValue) {
            return plain.toString();
        }
        ObjectReference object = (ObjectReference) plain;
        if (object instanceof ArrayReference) {
            return "size = " + ((ArrayReference) object).length();
        }
        try {
            if (is(object, "java.lang.Enum")) {
                Value name = object.getValue(field(object, "name"));
                return ((StringReference) name).value();
            }
            if (is(object, "java.util.Collection") || is(object, "java.util.Map")) {
                return "size = " + call(object, "size", "()I", thread, List.of());
            }
        } catch (Exception e) {
            // Shown like any other object then.
        }
        return simple(object.referenceType().name()) + "@" + object.uniqueID();
    }

    static String cut(String text) {
        return text.length() > LONGEST ? text.substring(0, LONGEST) + "…" : text;
    }

    static Field field(ObjectReference object, String name) {
        return object.referenceType().fieldByName(name);
    }

    /** Runs a method of the program; the signature is null for the only one of that name. */
    static Value call(ObjectReference on, String name, String signature, ThreadReference thread, List<Value> args)
            throws Exception {
        if (thread == null) {
            throw new IllegalStateException("no thread to run " + name);
        }
        List<Method> found = signature == null
                ? on.referenceType().methodsByName(name)
                : on.referenceType().methodsByName(name, signature);
        for (Method method : found) {
            if (!method.isStatic() && !method.isAbstract() && method.argumentTypeNames().size() == args.size()) {
                return on.invokeMethod(thread, method, args, ObjectReference.INVOKE_SINGLE_THREADED);
            }
        }
        throw new NoSuchMethodException(simple(on.referenceType().name()) + "." + name);
    }

    /** The parts of {@code value}, by name. */
    static Map<String, Value> children(Value value, ThreadReference thread) {
        Map<String, Value> parts = new LinkedHashMap<>();
        Value plain = unboxed(value);
        if (!(plain instanceof ObjectReference)) {
            return parts;
        }
        ObjectReference object = (ObjectReference) plain;
        try {
            if (is(object, "java.util.Map")) {
                Value entries = call(object, "entrySet", "()Ljava/util/Set;", thread, List.of());
                Value array = call((ObjectReference) entries, "toArray", "()[Ljava/lang/Object;", thread, List.of());
                for (Value entry : first((ArrayReference) array)) {
                    Value key = call((ObjectReference) entry, "getKey", "()Ljava/lang/Object;", thread, List.of());
                    Value held = call((ObjectReference) entry, "getValue", "()Ljava/lang/Object;", thread, List.of());
                    parts.put("[" + show(key, thread) + "]", held);
                }
                return parts;
            }
            if (is(object, "java.util.Collection")) {
                object = (ObjectReference) call(object, "toArray", "()[Ljava/lang/Object;", thread, List.of());
            }
        } catch (Exception e) {
            parts.clear();
        }
        if (object instanceof ArrayReference) {
            int index = 0;
            for (Value item : first((ArrayReference) object)) {
                parts.put("[" + index++ + "]", item);
            }
            return parts;
        }
        for (Field field : object.referenceType().allFields()) {
            if (!field.isStatic() && !field.isSynthetic()) {
                // `by lazy` and the like keep their object under another name.
                parts.putIfAbsent(field.name(), object.getValue(field));
            }
        }
        return parts;
    }

    private static List<Value> first(ArrayReference array) {
        int length = Math.min(array.length(), LONGEST);
        return length == 0 ? List.of() : array.getValues(0, length);
    }

    static boolean truth(Value value) {
        Value plain = unboxed(value);
        if (plain instanceof BooleanValue) {
            return ((BooleanValue) plain).value();
        }
        throw new IllegalArgumentException("not a Boolean");
    }

    static boolean whole(Value value) {
        return value instanceof IntegerValue
                || value instanceof LongValue
                || value instanceof com.sun.jdi.ShortValue
                || value instanceof com.sun.jdi.ByteValue;
    }
}
