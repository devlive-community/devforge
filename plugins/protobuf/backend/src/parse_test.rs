use super::*;

const SHOP: &str = r#"syntax = "proto3";
package shop.v1;
import "google/protobuf/timestamp.proto";
import public 'shop/v1/money.proto';
option java_package = "org.example";

// An order.
message Order {
  reserved 2, 9 to 11, 100 to max;
  reserved "old", "older";
  int64 id = 1 [(validate.rules).int64.gt = 0, deprecated = true];
  repeated Line lines = 3;
  map<string, Money> totals = 4;
  oneof paid { string card = 5; .shop.v1.Money cash = 6; }
  message Line { string sku = 1; }
  enum State { option allow_alias = true; NEW = 0; OPEN = 0; }
  State state = 0x7;
  google.protobuf.Timestamp message = 8;
}

service Orders {
  rpc Get (GetRequest) returns (stream Order) {
    option (google.api.http) = { get: "/v1/orders/{id}" };
  }
  rpc Put(stream Order) returns (Order);
}
extend google.protobuf.FieldOptions { optional string mask = 50001; }
"#;

#[test]
fn a_file_is_read_with_all_it_declares_and_names() {
    let file = parse(SHOP);
    assert_eq!(file.mistakes, []);
    assert_eq!(file.syntax.as_deref(), Some("proto3"));
    assert_eq!(file.package, "shop.v1");
    let imports: Vec<_> = file
        .imports
        .iter()
        .map(|i| (i.path.as_str(), i.public))
        .collect();
    let expected = [
        ("google/protobuf/timestamp.proto", false),
        ("shop/v1/money.proto", true),
    ];
    assert_eq!(imports, expected);
    let items: Vec<_> = file
        .items
        .iter()
        .map(|i| (i.kind, i.full.as_str()))
        .collect();
    assert_eq!(
        items,
        [
            (Kind::Message, "shop.v1.Order"),
            (Kind::Field, "shop.v1.Order.id"),
            (Kind::Field, "shop.v1.Order.lines"),
            (Kind::Field, "shop.v1.Order.totals"),
            (Kind::Oneof, "shop.v1.Order.paid"),
            (Kind::Field, "shop.v1.Order.card"),
            (Kind::Field, "shop.v1.Order.cash"),
            (Kind::Message, "shop.v1.Order.Line"),
            (Kind::Field, "shop.v1.Order.Line.sku"),
            (Kind::Enum, "shop.v1.Order.State"),
            (Kind::Value, "shop.v1.Order.NEW"),
            (Kind::Value, "shop.v1.Order.OPEN"),
            (Kind::Field, "shop.v1.Order.state"),
            (Kind::Field, "shop.v1.Order.message"),
            (Kind::Service, "shop.v1.Orders"),
            (Kind::Rpc, "shop.v1.Orders.Get"),
            (Kind::Rpc, "shop.v1.Orders.Put"),
            (Kind::Extend, "shop.v1.google.protobuf.FieldOptions"),
            (Kind::Field, "shop.v1.mask"),
        ]
    );
    let order = &file.items[0];
    assert_eq!(order.reserved, [(2, 2), (9, 11), (100, i64::MAX)]);
    assert_eq!(order.reserved_names, ["old", "older"]);
    assert!(file.items[9].alias);
    assert_eq!(file.items[12].number.map(|(n, _)| n), Some(7));
    assert_eq!(file.items[2].detail, "repeated Line");
    assert_eq!(file.items[15].detail, "(GetRequest) returns (stream Order)");
    let uses: Vec<_> = file.uses.iter().map(|u| u.span.of(SHOP)).collect();
    assert_eq!(
        uses,
        [
            "validate.rules",
            "Line",
            "Money",
            ".shop.v1.Money",
            "State",
            "google.protobuf.Timestamp",
            "GetRequest",
            "Order",
            "google.api.http",
            "Order",
            "Order",
            "google.protobuf.FieldOptions",
        ]
    );
}

fn mistakes(text: &str) -> Vec<(usize, &'static str, String)> {
    let found = parse(text).mistakes;
    found
        .into_iter()
        .map(|m| (m.span.start, m.key, m.name))
        .collect()
}

#[test]
fn a_mistake_is_said_once_and_what_follows_is_read() {
    let text = "message A {\n  string name = 1\n  int32 age = 2;\n}\nmessage B {}\n";
    assert_eq!(mistakes(text), [(28, "protobuf.missing", ";".into())]);
    let file = parse(text);
    let names: Vec<_> = file.items.iter().map(|i| i.full.as_str()).collect();
    assert_eq!(names, ["A", "A.name", "A.age", "B"]);
    assert_eq!(
        mistakes("message A { string = 1; }"),
        [(12, "protobuf.no-name", "name".into())]
    );
    assert_eq!(
        mistakes("message A {\n  int32 a = 1;\n"),
        [(10, "protobuf.open", "}".into())]
    );
    assert_eq!(mistakes("import \"a.proto;\n").len(), 1);
    assert_eq!(
        mistakes("class A {}\nenum E { A = 0; }"),
        [(0, "protobuf.unexpected", "class".into())]
    );
}

#[test]
fn any_beginning_of_a_file_is_read() {
    for (end, _) in SHOP.char_indices() {
        parse(&SHOP[..end]);
        parse(&SHOP[end..]);
    }
    parse("message é { string \"\\é = 1; /* é");
    parse("a: \"\\");
}

#[test]
fn old_groups_are_messages_with_a_number() {
    let file = parse("message A { repeated group Result = 1 { required string url = 2; } }");
    assert_eq!(file.mistakes, []);
    let names: Vec<_> = file
        .items
        .iter()
        .map(|i| (i.kind, i.full.as_str()))
        .collect();
    let expected = [
        (Kind::Message, "A"),
        (Kind::Message, "A.Result"),
        (Kind::Field, "A.Result.url"),
    ];
    assert_eq!(names, expected);
}
