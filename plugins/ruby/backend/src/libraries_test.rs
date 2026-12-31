use super::locked;

#[test]
fn gems_are_read_without_what_they_need() {
    let text = "GEM\n  remote: https://rubygems.org/\n  specs:\n    rack (3.0.8)\n    sinatra (4.0.0)\n      rack (>= 3.0.0, < 4)\n\nPLATFORMS\n  ruby\n\nDEPENDENCIES\n  sinatra\n";
    let folders: Vec<String> = locked(text).into_iter().map(|(_, folder)| folder).collect();
    assert_eq!(folders, ["rack-3.0.8", "sinatra-4.0.0"]);
}
