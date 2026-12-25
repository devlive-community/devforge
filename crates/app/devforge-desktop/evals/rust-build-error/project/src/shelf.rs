use crate::item::Item;

/// The items that have to be ordered: those with fewer than the least there should be.
pub fn to_order(items: &[Item]) -> Vec<&Item> {
    items.iter().filter(|item| item.count < item.least).collect()
}
