/// Something in stock.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    pub count: u32,
    /// The least there should be; none for things that are not ordered again.
    pub least: Option<u32>,
}
