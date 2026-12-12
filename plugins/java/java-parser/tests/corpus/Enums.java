package org.example.enums;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
@Target({ElementType.TYPE, ElementType.METHOD, ElementType.TYPE_USE})
@interface Marker {
    String value() default "";

    int[] levels() default {1, 2};

    Class<?> type() default Object.class;

    Level level() default @Level(rank = 1);
}

@interface Level {
    int rank();
}

/** Planets, with bodies, constructors and abstract methods. */
public enum Enums implements Comparable<Enums>, Runnable {
    MERCURY(3.303e+23, 2.4397e6) {
        @Override
        public void run() {}
    },
    VENUS(4.869e+24, 6.0518e6) {
        @Override
        public void run() {
            System.out.println(name());
        }
    },
    @Deprecated EARTH(5.976e+24, 6.37814e6) {
        public void run() {}
    };

    private final double mass;
    private final double radius;
    static final double G = 6.67300E-11;

    Enums(double mass, double radius) {
        this.mass = mass;
        this.radius = radius;
    }

    @Marker(value = "gravity", levels = {}, level = @Level(rank = 2))
    double surfaceGravity() {
        return G * mass / (radius * radius);
    }

    enum Empty {}

    enum Trailing { A, B, }

    enum WithSemicolon { A, B; }
}
