use super::{Order, resolve};

fn ids(items: &[(Option<&str>, &Order)]) -> Vec<String> {
    resolve(items)
        .into_iter()
        .map(|i| items[i].0.unwrap_or("?").to_string())
        .collect()
}

#[test]
fn keeps_registration_order_without_constraints() {
    let any = Order::Any;
    assert_eq!(
        ids(&[(Some("a"), &any), (Some("b"), &any), (Some("c"), &any)]),
        ["a", "b", "c"]
    );
}

#[test]
fn honours_first_last_before_and_after() {
    let (first, last, any) = (Order::First, Order::Last, Order::Any);
    let before_a = Order::Before("a".into());
    let after_c = Order::After("c".into());
    assert_eq!(
        ids(&[
            (Some("a"), &any),
            (Some("z"), &last),
            (Some("b"), &before_a),
            (Some("c"), &first),
            (Some("d"), &after_c),
        ]),
        ["c", "b", "a", "d", "z"]
    );
}

#[test]
fn ignores_unknown_targets_and_survives_cycles() {
    let before_x = Order::Before("x".into());
    let before_b = Order::Before("b".into());
    let before_a = Order::Before("a".into());
    assert_eq!(
        ids(&[(Some("a"), &before_x), (None, &Order::Any)]),
        ["a", "?"]
    );
    let order = ids(&[(Some("a"), &before_b), (Some("b"), &before_a)]);
    assert_eq!(order.len(), 2);
}
