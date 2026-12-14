use super::to_markdown;

#[test]
fn a_description_keeps_its_html_and_loses_the_comment_s_marks() {
    let doc =
        "/**\n     * Returns the <b>first</b> item.\n     *\n     *     indented text\n     */";
    assert_eq!(
        to_markdown(doc),
        "Returns the <b>first</b> item.\n\nindented text"
    );
    assert_eq!(to_markdown("/** One line. */"), "One line.");
    assert_eq!(to_markdown("/** */"), "");
}

#[test]
fn inline_tags_become_code_and_text() {
    let doc = "/** Like {@code List<T>} and {@link Map#get(Object) get}, see {@link #size()},\n * {@linkplain Set sets}, {@literal a<b} {@inheritDoc} */";
    assert_eq!(
        to_markdown(doc),
        "Like <code>List&lt;T&gt;</code> and <code>get</code>, see <code>size()</code>,\n\
         sets, a&lt;b"
    );
    assert_eq!(
        to_markdown("/** {@code a{b}c} and {@link java.util.List} */"),
        "<code>a{b}c</code> and <code>java.util.List</code>"
    );
}

#[test]
fn block_tags_become_sections() {
    let doc = r#"/**
     * Adds an item.
     *
     * @param item the item to add,
     *        never null
     * @param <T> the type
     * @return {@code true} when it changed
     * @throws IllegalStateException if full
     * @see List#add(Object)
     * @see "The Java Language"
     * @since 1.2
     * @deprecated use {@link #put} instead
     * @custom ignored
     */"#;
    assert_eq!(
        to_markdown(doc),
        "Adds an item.\n\n\
         **Parameters:**\n\
         - <code>item</code> – the item to add,\nnever null\n\
         - <code>&lt;T&gt;</code> – the type\n\n\
         **Returns:** <code>true</code> when it changed\n\n\
         **Throws:**\n\
         - <code>IllegalStateException</code> – if full\n\n\
         **See Also:**\n\
         - <code>List.add(Object)</code>\n\
         - \"The Java Language\"\n\n\
         **Since:** 1.2\n\n\
         **Deprecated:** use <code>put</code> instead"
    );
}

#[test]
fn pre_keeps_its_lines_and_at_signs() {
    let doc =
        "/**\n * Example:\n * <pre>\n *   @Override\n *   int x;\n * </pre>\n * @since 2\n */";
    assert_eq!(
        to_markdown(doc),
        "Example:\n<pre>\n  @Override\n  int x;\n</pre>\n\n**Since:** 2"
    );
}

#[test]
fn snippets_keep_their_lines() {
    let doc = "/**\n * Like this:\n *\n * {@snippet :\n * if (x < 0) {\n *   fail();\n * }\n * }\n *\n * <p>Done.\n */";
    assert_eq!(
        to_markdown(doc),
        "Like this:\n\n<pre><code>if (x &lt; 0) {\n  fail();\n}</code></pre>\n\n<p>Done."
    );
}
