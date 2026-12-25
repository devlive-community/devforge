use stock::item::Item;
use stock::report::order_list;
use stock::shelf::to_order;

fn item(name: &str, count: u32, least: Option<u32>) -> Item {
    Item { name: name.into(), count, least }
}

#[test]
fn only_items_below_their_least_are_ordered() {
    let items = [
        item("nails", 3, Some(10)),
        item("glue", 5, Some(5)),
        item("sign", 0, None),
        item("tape", 0, Some(1)),
    ];
    let names: Vec<&str> = to_order(&items).iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["nails", "tape"]);
    assert_eq!(order_list(&items), "nails: 3 of 10\ntape: 0 of 1\n");
}
