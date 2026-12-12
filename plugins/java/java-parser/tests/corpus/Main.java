// An implicitly declared class with an instance main method.
import module java.base;

final String greeting = "Hello";

void main() {
    var names = List.of("a", "b");
    for (var name : names) {
        IO.println(greeting + ", " + name);
    }
}

String shout(String s) {
    return s.toUpperCase();
}
