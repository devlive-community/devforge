package org.example.modern;

import java.util.List;
import java.util.function.*;

/** Records, sealed types, patterns, switch expressions, text blocks and lambdas. */
public sealed interface Modern permits Modern.Circle, Modern.Square, Modern.Group {

    record Point(double x, double y) {
        Point {
            if (Double.isNaN(x) || Double.isNaN(y)) {
                throw new IllegalArgumentException();
            }
        }

        static Point origin() {
            return new Point(0, 0);
        }
    }

    record Circle(Point center, double radius) implements Modern {}

    record Square(Point corner, double side) implements Modern {}

    non-sealed interface Group extends Modern {
        List<Modern> members();
    }

    default double area() {
        return switch (this) {
            case Circle(Point center, var radius) when radius > 0 -> Math.PI * radius * radius;
            case Circle c -> 0;
            case Square(var corner, double side) -> side * side;
            case Group g -> {
                double sum = 0;
                for (Modern member : g.members()) {
                    sum += member.area();
                }
                yield sum;
            }
        };
    }

    static String describe(Object o) {
        if (o instanceof String s && !s.isEmpty()) {
            return "text " + s;
        } else if (o instanceof Point(var x, var y)) {
            return "point " + x + "," + y;
        } else if (!(o instanceof Number n)) {
            return "other";
        }
        return switch (n) {
            case Integer i when i > 10 -> "big int";
            case Integer i -> "int";
            case null, default -> "number";
        };
    }

    static String kind(int day) {
        String result;
        switch (day) {
            case 1, 7:
                result = "weekend";
                break;
            case 2:
            case 3:
                result = "early";
                break;
            default:
                result = "late";
        }
        return result;
    }

    static void lambdas() {
        Runnable r = () -> {};
        Function<String, Integer> length = String::length;
        BiFunction<Integer, Integer, Integer> add = (a, b) -> a + b;
        BinaryOperator<Integer> max = (final Integer a, final Integer b) -> a >= b ? a : b;
        Supplier<List<String>> make = java.util.ArrayList::new;
        IntFunction<int[]> array = int[]::new;
        Function<Integer, Function<Integer, Integer>> curried = a -> b -> a * b;
        Object cast = (Runnable & java.io.Serializable) () -> System.out.println("hi");
        var text = """
            Hello, "world"!
              indented \
            joined
            """;
        var unused = switch (text.length()) {
            case 0 -> throw new IllegalStateException();
            default -> text.strip();
        };
        r.run();
    }

    static int unnamed(Object o) {
        return switch (o) {
            case Point(var x, _) -> (int) x;
            case Circle _ -> 1;
            default -> 0;
        };
    }
}
