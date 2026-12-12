package org.example.literals;

/** Every kind of literal, comment and escape. */
class Literals {
    // Integers.
    int decimal = 1_234_567;
    int hex = 0xCAFE_BABE;
    int octal = 0777;
    int binary = 0b1010_1010;
    long big = 9_223_372_036_854_775_807L;
    long hexLong = 0x7fffffffffffffffl;

    /* Floating point. */
    float f = 1.5f;
    double d = 1e-9;
    double e = .5;
    double g = 1.;
    double h = 0x1.8p1;
    double i = 1_000.000_1d;

    /** Characters and strings. */
    char quote = '\'';
    char unicode = '\u00e9';
    char octalChar = '\101';
    String escapes = "tab\tnew line\n\"quoted\" \\ \s";
    String empty = "";
    String block = """
        <html>
            <body>"embedded" \""" and \\</body>
        </html>""";
    boolean yes = true, no = false;
    Object nothing = null;

    int \u0061sciiName = 1;
}
