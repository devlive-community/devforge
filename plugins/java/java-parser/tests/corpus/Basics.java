/*
 * Classes, members, generics and annotations as most code uses them.
 */
package org.example.basics;

import java.io.Serializable;
import java.util.*;
import java.util.function.Function;
import static java.util.Objects.requireNonNull;

/**
 * A container that keeps its items in order.
 *
 * @param <T> what it keeps
 */
@SuppressWarnings({"unchecked", "rawtypes"})
public abstract class Basics<T extends Comparable<? super T> & Serializable>
        extends AbstractCollection<T> implements Cloneable, Iterable<T> {

    public static final int DEFAULT_SIZE = 0x10;
    private static final long serialVersionUID = 1_000L;
    protected transient volatile Object[] items = new Object[DEFAULT_SIZE], spare;
    private int size, modCount;
    int[][] grid = {{1, 2}, {3, 4}, {}};
    char separator = '\t';

    static {
        System.loadLibrary("basics");
    }

    {
        size = 0;
    }

    protected Basics() {
        this(DEFAULT_SIZE);
    }

    protected Basics(int capacity) {
        super();
        if (capacity < 0) {
            throw new IllegalArgumentException("capacity: " + capacity);
        }
        items = new Object[capacity];
    }

    @Override
    public int size() {
        return size;
    }

    @SafeVarargs
    public final <R> List<R> mapAll(Function<? super T, ? extends R> mapper, T... extra) {
        List<R> out = new ArrayList<>(size + extra.length);
        for (int i = 0; i < size; i++) {
            out.add(mapper.apply((T) items[i]));
        }
        for (T t : extra) out.add(mapper.apply(t));
        return out;
    }

    public synchronized boolean add(T item) {
        requireNonNull(item, "item");
        if (size == items.length) {
            items = Arrays.copyOf(items, size << 1 | 1);
        }
        items[size++] = item;
        modCount += 1;
        return true;
    }

    @Override
    public Iterator<T> iterator() {
        return new Iterator<T>() {
            private int next;

            @Override
            public boolean hasNext() {
                return next < size;
            }

            @Override
            public T next() {
                if (!hasNext()) throw new NoSuchElementException();
                return (T) items[next++];
            }
        };
    }

    public Basics<T> clone() throws CloneNotSupportedException {
        Basics<T> copy = (Basics<T>) super.clone();
        copy.items = items.clone();
        return copy;
    }

    abstract void check(@Deprecated final Basics<T> this, int level) throws Exception;

    protected native int nativeHash();

    static int shifts(int a, long b) {
        int c = a >> 2;
        c >>>= 1;
        c <<= 3;
        long d = b >>> 4;
        return (int) (c + d) >= 0 ? c : -c;
    }

    static class Node<K, V> implements Map.Entry<K, V> {
        final K key;
        V value;
        Node<K, V> next;

        Node(K key, V value) {
            this.key = key;
            this.value = value;
        }

        public K getKey() { return key; }

        public V getValue() { return value; }

        public V setValue(V value) {
            V old = this.value;
            this.value = value;
            return old;
        }
    }

    private interface Visitor<R> {
        R visit(Node<?, ?> node);

        default R visitAll(Node<?, ?>... nodes) {
            R last = null;
            for (Node<?, ?> node : nodes) last = visit(node);
            return last;
        }

        static <R> Visitor<R> constant(R value) {
            return node -> value;
        }
    }
}
