package shapes;

/** A sealed interface, a record, an enum and an interface method. */
public sealed interface Shape permits Shape.Circle, Shape.Square {
    double area();

    default String label() {
        return getClass().getSimpleName();
    }

    record Circle(@Deprecated double radius) implements Shape {
        public double area() {
            return Math.PI * radius * radius;
        }
    }

    record Square(double side) implements Shape {
        public double area() {
            return side * side;
        }
    }

    enum Kind { ROUND, ANGULAR }
}
