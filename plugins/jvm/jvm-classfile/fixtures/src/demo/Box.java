package demo;

import java.io.IOException;
import java.io.Serializable;
import java.util.List;
import java.util.Map;
import java.util.function.Supplier;

/** Generics, constants, nested and local classes, throws and varargs. */
@Deprecated
public class Box<T extends Comparable<? super T> & Serializable> implements Supplier<T> {
    public static final int SIZE = 42;
    public static final long BIG = 1L << 40;
    public static final double HALF = 0.5;
    public static final String GREETING = "héllo 😀 \0 end";

    private T value;
    protected Map<String, List<? extends Number>> table;

    public Box(T value) {
        this.value = value;
    }

    @Override
    public T get() {
        return value;
    }

    @SafeVarargs
    public static <E extends T, T> List<T> of(String name, E... items) throws IOException, IllegalStateException {
        Runnable local = new Runnable() {
            @Override
            public void run() {}
        };
        local.run();
        return List.of(items);
    }

    public class Inner<U> {
        public Map.Entry<T, U> pair;
    }

    public static class Nested {}
}
