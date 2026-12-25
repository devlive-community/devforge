use crate::item::Item;
use crate::shelf::to_order;

/// One line for each item to order, such as `nails: 3 of 10`.
pub fn order_list(items: &[Item]) -> String {
    to_order(items)
        .iter()
        .map(|item| format!("{}: {} of {}\n", item.name, item.count, item.least))
        .collect()
}
