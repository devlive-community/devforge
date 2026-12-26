use std::sync::Arc;

use devforge_classes::{World, service, structure};
use serde_json::Value;

use super::*;

const SHOP: &str = r#"<?php
declare(strict_types=1);

namespace Shop;

use Shop\Store\{Repository, Row as Line};

/**
 * An order.
 *
 * @property-read string $label
 */
#[Entity]
final class Order extends Base implements \Countable
{
    use Logs;

    const LIMIT = 10;
    private static ?self $last = null;
    /** @var Line[] */
    protected array $lines = [];

    public function __construct(private Repository $repository, public readonly int $id = 1) {}

    /** What it costs. */
    public function total(float $rate, string ...$notes): float
    {
        $sum = 0;
        foreach ($this->lines as $line) {
            $sum += $line->price;
        }
        return $sum;
    }

    public static function make(): static { return new static(new Repository()); }
}

enum State: string { case Open = 'open'; case Done = 'done'; public function isOpen(): bool { return true; } }

function helper(Order $order): ?Order { return $order; }
"#;

const STORE: &str = r"<?php
namespace Shop\Store;
class Repository {
    public function find(int $id): ?Row { return null; }
    private function secret(): void {}
}
class Row { public float $price; public function order(): \Shop\Order {} }
";
const BASE: &str = "<?php\nnamespace Shop;\nabstract class Base { protected function touch(): void {} public function name(): string { return ''; } }\ntrait Logs { public function log(string $line): void {} }\n";

fn world(text: &str) -> World {
    let files = [
        ("main.php", text),
        ("Order.php", SHOP),
        ("Store.php", STORE),
        ("Base.php", BASE),
    ];
    let files = files.map(|(path, text)| Arc::new(read(Path::new(path), text)));
    World::new(files.to_vec())
}

/// The completions at `|`.
fn complete(text: &str) -> Vec<Value> {
    let offset = text.find('|').expect("a place");
    let answer = service::complete(&world(&text.replacen('|', "", 1)), offset);
    answer["items"].as_array().expect("items").clone()
}

fn labels(text: &str) -> Vec<String> {
    let items = complete(text).into_iter();
    items
        .map(|item| item["label"].as_str().expect("label").to_string())
        .collect()
}

#[test]
fn a_file_is_read_with_all_it_declares() {
    let file = read(Path::new("Order.php"), SHOP);
    let said: Vec<String> = file
        .decls
        .iter()
        .map(|d| format!("{:?} {} {}", d.kind, d.full, d.ty.as_deref().unwrap_or("-")))
        .collect();
    let expected = [
        "Class Shop\\Order -",
        "Property $label string",
        "Constant LIMIT -",
        "Property $last ?self",
        "Property $lines Line[]",
        "Constructor __construct -",
        "Property $repository Repository",
        "Property $id int",
        "Method total float",
        "Method make static",
        "Enum Shop\\State string",
        "Case Open -",
        "Case Done -",
        "Method isOpen bool",
        "Function Shop\\helper ?Order",
    ];
    assert_eq!(said, expected);
    assert_eq!(file.decls[0].bases, ["Base", "\\Countable", "Logs"]);
    assert_eq!(file.decls[0].attributes, ["Entity"]);
    assert_eq!(file.decls[8].doc, "What it costs.");
    assert_eq!(file.decls[8].params[1].ty.as_deref(), Some("string[]"));
    let imports: Vec<_> = file
        .imports
        .iter()
        .map(|i| (i.alias.as_deref(), i.full.as_str()))
        .collect();
    assert_eq!(
        imports,
        [
            (Some("Repository"), "Shop\\Store\\Repository"),
            (Some("Line"), "Shop\\Store\\Row")
        ]
    );
    assert_eq!(file.mistakes, []);
}

#[test]
fn members_are_completed_through_what_gives_them() {
    let head = "<?php\nnamespace App;\nuse Shop\\Order;\n";
    let after = |code: &str| labels(&format!("{head}{code}"));
    let order = ["$x"; 0];
    assert_eq!(order.len(), 0);
    let all = after("function f(Order $o) { $o->| }");
    assert_eq!(all, ["label", "id", "total", "name", "log"]);
    assert_eq!(after("$o = Order::make(); $o->to|"), ["total"]);
    assert_eq!(
        after("$o = \\Shop\\helper(new Order()); $o?->to|;"),
        ["total"]
    );
    assert_eq!(after("Order::|"), ["LIMIT", "make"]);
    assert_eq!(after("\\Shop\\State::|"), ["Open", "Done"]);
    assert_eq!(after("\\Shop\\State::Open->|"), ["isOpen"]);
    let store = "$r = new \\Shop\\Store\\Repository(); ";
    assert_eq!(after(&format!("{store}$r->|")), ["find"]);
    assert_eq!(
        after(&format!("{store}$r->find(1)->order()->na|")),
        ["name"]
    );
    assert_eq!(
        after(&format!(
            "{store}$row = $r->find(1);\nif ($row) {{ $row->| }}"
        )),
        ["price", "order"]
    );
    // An item that takes nothing is complete; one with arguments waits for them.
    let made = complete(&format!("{head}Order::ma|"));
    assert_eq!(made[0]["insert"], "make()");
    let total = complete(&format!("{head}(new Order())->to|"));
    assert_eq!(
        (&total[0]["insert"], &total[0]["snippet"]),
        (&"total(${0})".into(), &true.into())
    );
}

#[test]
fn a_class_sees_what_is_its_own() {
    let inside = SHOP.replace("$sum = 0;", "$this->|; $sum = 0;");
    let labels = labels(&inside);
    for name in ["lines", "repository", "touch", "log", "total"] {
        assert!(labels.contains(&name.to_string()), "{name} in {labels:?}");
    }
    let looped = SHOP.replace("$sum += $line->price;", "$line->|;");
    assert_eq!(super::tests::labels(&looped), ["price", "order"]);
    let own = SHOP.replace("$sum = 0;", "self::|; $sum = 0;");
    assert!(super::tests::labels(&own).contains(&"$last".to_string()));
}

#[test]
fn names_not_known_yet_are_imported() {
    let items = complete("<?php\nnamespace App;\n\n$r = new Repo|");
    assert_eq!(items[0]["label"], "Repository");
    let edit = &items[0]["edits"][0];
    assert_eq!(edit["insert"], "\n\nuse Shop\\Store\\Repository;");
    assert_eq!(edit["start"], "<?php\nnamespace App;".len());
    let known = complete("<?php\nnamespace App;\nuse Shop\\Store\\Repository;\nnew Repo|");
    assert_eq!(known[0].get("edits"), None);
    assert_eq!(
        labels("<?php\nuse Shop\\Store\\R|;"),
        ["Shop\\Store\\Repository", "Shop\\Store\\Row",]
    );
    assert_eq!(
        labels("<?php\nnew \\Shop\\Store\\Ro|"),
        Vec::<String>::new()
    );
}

#[test]
fn variables_are_those_of_the_function() {
    let text = "<?php $far = 1; function f(int $one, $two) { $three = 2; $t| } $last = 1;";
    assert_eq!(labels(text), ["$three", "$two"]);
    assert!(labels("<?php // new Ord|").is_empty());
    assert!(labels("<?php $a = 'Ord|'").is_empty());
    assert!(labels("<p>Ord| <?php ").is_empty());
}

#[test]
fn a_name_leads_to_what_it_stands_for() {
    let at = |text: &str, word: &str| {
        let world = world(text);
        let offset = text.rfind(word).expect("word") + 1;
        let place = service::definition(&world, offset)[0].clone();
        let hover = service::hover(&world, offset)["markdown"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        (
            place["path"].as_str().unwrap_or_default().to_string(),
            hover,
        )
    };
    let text = "<?php\nuse Shop\\Order;\n$o = new Order($r); $o->total(1);";
    let (path, hover) = at(text, "total");
    assert_eq!(path, "Order.php");
    assert!(
        hover.contains("public function total(float $rate, string ...$notes): float"),
        "{hover}"
    );
    assert!(
        hover.contains("`Shop\\Order`") && hover.contains("What it costs."),
        "{hover}"
    );
    assert!(at(text, "Order($r").1.contains("__construct"));
    assert_eq!(at(text, "Order;").0, "Order.php");
    assert_eq!(at("<?php $a = 1; echo $a;", "$a").0, "main.php");
}

#[test]
fn pages_and_half_written_code_are_read_too() {
    let text = "<html><?php if ($a): ?><b>x</b><?php endif ?>\n<?= $a->b ?></html>";
    let shown = structure::analyze(&read(Path::new("a.phtml"), text));
    assert_eq!(shown["diagnostics"], serde_json::json!([]));
    let styles = shown["highlights"].as_array().expect("styles");
    let keywords = styles
        .iter()
        .find(|s| s["style"] == "keyword")
        .expect("keywords");
    let spans: Vec<usize> = serde_json::from_value(keywords["spans"].clone()).expect("spans");
    let words: Vec<&str> = spans.chunks(2).map(|s| &text[s[0]..s[1]]).collect();
    assert_eq!(
        words,
        [
            "html", "<?php", "if", "?>", "b", "b", "<?php", "endif", "?>", "<?=", "?>", "html",
        ]
    );
    // Cut off anywhere, it is still read.
    for end in (0..SHOP.len()).filter(|end| SHOP.is_char_boundary(*end)) {
        let world = world(&SHOP[..end]);
        service::complete(&world, end);
        service::hover(&world, end);
        structure::analyze(world.current());
    }
    let open = read(Path::new("a.php"), "<?php function f() { if (1) { ");
    assert_eq!(open.mistakes.len(), 2);
}

#[test]
fn a_file_runs_when_it_does_something_itself() {
    let starts = |text: &str| starts(&read(Path::new("a.php"), text));
    assert_eq!(starts("<?php\nrequire 'a.php';\n"), Some(1));
    assert_eq!(starts("<?php\nrequire 'a.php';\nclass A {}\n"), None);
    assert_eq!(starts(SHOP), None);
    assert_eq!(
        starts("<?php\nnamespace A;\nuse B;\n\nfunction f() {}\n\necho 1;"),
        Some(6)
    );
}
