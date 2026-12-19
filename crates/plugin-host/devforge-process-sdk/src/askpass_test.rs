use super::*;

#[test]
fn git_s_prompts_get_the_user_name_or_the_password() {
    assert_eq!(
        answer("Username for 'https://github.com': ", "ann", "t"),
        "ann"
    );
    assert_eq!(
        answer("Password for 'https://ann@github.com': ", "ann", "t"),
        "t"
    );
}

#[test]
fn the_environment_names_this_program_to_answer() {
    let env = env("ann", "t").expect("env");
    let names: Vec<&str> = env.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"GIT_ASKPASS"));
    assert!(env.contains(&(PASSWORD.to_string(), "t".into())));
}
