package demo;

import java.io.IOException;
import java.io.Serializable;
import java.util.*;
import java.util.function.Function;

public class Shapes<T extends Comparable<T> & Serializable> extends AbstractList<T> implements RandomAccess {
    private final List<T> items = new ArrayList<>();
    protected Map.Entry<String, ? extends Number> last;
    static int[][] grid;
    transient int @Tag [] entries;
    String @Tag [] @Tag [] names @Tag [];

    @java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
    @interface Tag {}

    static int hash(@Tag Object @Tag ... objects) {
        int @Tag [] @Tag [] seen = new int[1] @Tag [];
        return objects.length + seen.length;
    }
    Kind kind = Kind.ROUND;

    enum Kind implements Comparator<String> {
        ROUND, SQUARE;

        @Override
        public int compare(String a, String b) {
            return a.length() - b.length();
        }
    }

    interface Visitor<R> extends Function<Shape, R> {
        R visit(Shape shape) throws IOException;
    }

    sealed interface Shape permits Circle, Square {}

    record Circle(double radius) implements Shape {
        Circle {
            if (radius < 0) {
                throw new IllegalArgumentException();
            }
        }
    }

    record Square(double side, String label) implements Shape {}

    public Shapes(Collection<? extends T> initial) {
        items.addAll(initial);
    }

    @Override
    public T get(int index) {
        return items.get(index);
    }

    @Override
    public int size() {
        return items.size();
    }

    static <E extends Number> double sum(List<? super E> sink, E... values) {
        double total = 0;
        for (E value : values) {
            total += value.doubleValue();
            sink.add(value);
        }
        return total;
    }

    static double area(Shape shape) {
        if (shape instanceof Circle c && c.radius() > 0) {
            double r = c.radius();
            return Math.PI * r * r;
        }
        if (!(shape instanceof Square(double side, String label))) {
            return 0;
        }
        return side * side + label.length();
    }

    static String describe(Object value) {
        return switch (value) {
            case Integer i when i > 10 -> "big " + i;
            case Integer i -> "small " + i;
            case String s -> s;
            default -> String.valueOf(value);
        };
    }

    int count(String text) throws IOException {
        int found = 0;
        outer:
        for (int i = 0, n = text.length(); i < n; i++) {
            char c = text.charAt(i);
            if (c == ' ') {
                continue outer;
            }
            found++;
        }
        try (StringReader reader = new StringReader(text)) {
            int read = reader.read();
            found += read;
        } catch (IllegalStateException | UnsupportedOperationException e) {
            throw new IOException(e);
        } catch (RuntimeException e) {
            found = -1;
        }
        final int counted = found;
        Function<String, Integer> length = s -> s.length() + counted;
        Function<Integer, Integer> twice = (Integer x) -> x * 2;
        java.util.function.BiFunction<Integer, Integer, Integer> plus = (a, b) -> a + b;
        found = plus.apply(found, 1);
        return twice.apply(length.apply(text));
    }

    abstract static class Base {
        protected int size;

        abstract int get();
    }

    static class StringReader extends java.io.StringReader {
        StringReader(String text) {
            super(text);
        }
    }

    <K, V extends List<K>> Map<K, V> index(Iterable<? extends V> groups) {
        Map<K, V> out = new HashMap<>();
        for (V group : groups) {
            K key = group.get(0);
            out.put(key, group);
        }
        return out;
    }

    void shadow(int kind) {
        int size = kind;
        this.kind = Kind.SQUARE;
        Runnable task = () -> {
            int inner = size + kind;
            System.out.println(inner);
        };
        task.run();
        Runnable anonymous = new Runnable() {
            int size = 3;

            @Override
            public void run() {
                System.out.println(kind + size);
            }
        };
        class Local {
            int twice() {
                return size * 2 + kind;
            }

            class Inner {
                int thrice() {
                    return size * 3;
                }
            }
        }
        Base base = new Base() {
            @Override
            int get() {
                return size + kind;
            }
        };
        anonymous.run();
        new Local().twice();
    }
}
