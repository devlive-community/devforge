/** A module with every kind of directive. */
@Deprecated(since = "9")
open module org.example.app {
    requires java.base;
    requires transitive java.sql;
    requires static java.compiler;
    exports org.example.api;
    exports org.example.internal to org.example.tests, org.example.tools;
    opens org.example.model;
    opens org.example.data to com.fasterxml.jackson.databind;
    uses org.example.spi.Plugin;
    provides org.example.spi.Plugin with org.example.impl.First, org.example.impl.Second;
}
