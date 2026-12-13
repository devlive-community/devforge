package demo;

import java.io.IOException;
import java.io.Serializable;
import java.util.List;
import java.util.Map;

/**
 * Every kind of declaration a stub holds.
 *
 * @deprecated only a fixture
 */
@Deprecated
public class Outer<T extends Comparable<T> & Serializable> implements Comparable<Outer<T>> {
    public static final int SIZE = 42;
    public static final long BIG = 1099511627776L;
    public static final String NAME = "a\"b\n";
    public static final char LETTER = 'x';
    public static final boolean FLAG = true;
    public static final double HALF = 0.5;
    protected Map<String, List<? extends Number>> table;
    private transient volatile int[] counts;

    public Outer(T value) {}

    @Override
    public int compareTo(Outer<T> other) {
        return 0;
    }

    @SafeVarargs
    public static <E> List<E> of(final String name, E... items) throws IOException {
        return List.of(items);
    }

    public class Inner<U> {
        public Map.Entry<T, U> pair;

        public Inner(U first) {}
    }

    public static class Nested {}

    public enum Kind {
        ROUND,
        ANGULAR;

        Kind() {}
    }

    public record Point(int x, int... ys) {
        public Point {}
    }

    public interface Shape {
        double area();

        default String label() {
            return "";
        }

        static Shape unit() {
            return null;
        }
    }

    public sealed interface Sealed permits Leaf {}

    public static final class Leaf implements Sealed {}

    public @interface Tag {
        String value() default "none";

        int[] numbers() default {1, -2};

        Class<?> type() default Object.class;

        Kind kind() default Kind.ROUND;
    }

    void local() {
        class Local {}
        Runnable task = new Runnable() {
            @Override
            public void run() {}
        };
        task.run();
        new Local();
    }
}
