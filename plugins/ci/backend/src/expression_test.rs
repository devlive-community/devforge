use super::*;

fn read(text: &str) -> Vec<String> {
    let whole = Span::new(0, text.len());
    let found = inside(text, whole);
    let chains = found.into_iter().flat_map(|span| chains(text, span));
    chains
        .map(|chain| {
            for (name, at) in &chain.parts {
                assert_eq!(&text[at.start..at.end], name);
            }
            let names: Vec<_> = chain.parts.into_iter().map(|(name, _)| name).collect();
            format!(
                "{}{}",
                names.join("/"),
                if chain.called { "()" } else { "" }
            )
        })
        .collect()
}

#[test]
fn names_are_found_with_their_places() {
    assert_eq!(
        read("a ${{ needs.build.outputs['my-tag'] }} b ${{ inputs.x == 'it''s steps.no' }}"),
        ["needs/build/outputs/my-tag", "inputs/x"]
    );
    assert_eq!(
        read("${{ contains(needs.*.result, 'x') && steps.a-b.outcome != 0x1f }}"),
        ["contains()", "needs", "steps/a-b/outcome"]
    );
    assert_eq!(
        read("${{ matrix[github.job].x }}"),
        ["matrix", "github/job"]
    );
}

#[test]
fn what_is_not_finished_is_read_too() {
    assert_eq!(read("${{ needs.\nnext: ${{ a }}"), ["needs", "a"]);
    assert_eq!(read("${{ steps['a"), ["steps"]);
    let text = "${{ needs.build.out";
    assert_eq!(
        typed(text, 3, text.len()),
        Some((vec!["needs".into(), "build".into()], 16))
    );
    assert_eq!(typed("${{ 'needs.", 3, 11), None);
}
