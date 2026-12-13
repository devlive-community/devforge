/** A module with every directive. */
module demo.shapes {
    requires transitive java.logging;
    requires static java.compiler;
    exports demo;
    exports shapes to java.base;
    opens shapes;
    uses java.util.function.Supplier;
    provides java.lang.Runnable with demo.Task;
}
