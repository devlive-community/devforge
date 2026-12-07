use serde_json::{Value, json};

use super::{CreateParams, params};

#[test]
fn a_call_without_parameters_takes_the_defaults() {
    let created: CreateParams = params(Value::Null).expect("defaults");
    assert_eq!((created.cols, created.rows, created.cwd), (80, 24, None));
    let sized: CreateParams = params(json!({ "cols": 120, "rows": 40 })).expect("sized");
    assert_eq!((sized.cols, sized.rows), (120, 40));
    assert!(params::<CreateParams>(json!("wide")).is_err());
}
