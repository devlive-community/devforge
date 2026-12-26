use std::sync::Arc;

use devforge_classes::{Kind, World, service, structure};
use serde_json::Value;

use super::*;

const SHOP: &str = r#"using System.Collections.Generic;
using Io = System.IO;

namespace Shop;

/// <summary>An order of <see cref="Shop.Line"/>s.</summary>
[Serializable]
public sealed partial class Order : Base, ICountable<Line>
{
    private readonly List<Line> lines = new();
    public const int Limit = 10, Least = 1;
    public static Order Empty { get; } = new Order(0);
    public int Id { get; }
    public decimal Total => lines.Sum(line => line.Price);
    public event EventHandler? Changed;

    public Order(int id) : base(id) { Id = id; }

    /// <summary>Adds one.</summary>
    /// <param name="line">what to add</param>
    public async Task<Line> AddAsync(Line line, int count = 1)
    {
        foreach (var known in lines)
        {
            if (known.Price > 3) { }
        }
        await Task.Delay(1);
        return line;
    }

    public Line this[int index] => lines[index];
    public static bool operator ==(Order a, Order b) => a.Id == b.Id;
    public T Get<T>(string key) where T : class { return null!; }

    private enum Mode { Slow, Fast = 2 }
}

public record Line(string Name, decimal Price) { public Order? Owner { get; init; } }

public static class Lines { public static Line First(this Order order) => order[0]; }
"#;
const BASE: &str = r"namespace Shop
{
    public interface ICountable<T> { int Count { get; } T Best(); }
    public abstract class Base
    {
        protected Base(int id) { }
        protected void Touch() { }
        public virtual string Describe() => string.Empty;
    }
}
namespace Store.Data { public class Repository { public Shop.Order Find(int id) => null; internal int Size; } }
";
/// What stands for .NET here.
const NET: &str = r"namespace System {
    public class Object { public string ToString() => null; }
    public class String { public int Length { get; } public string Trim() => null; public static bool IsNullOrEmpty(string value) => true; }
}
namespace System.Collections.Generic {
    public interface IEnumerable<T> { }
    public class List<T> : IEnumerable<T> { public void Add(T item) { } public int Count { get; } public T Find(int at) => default; }
    public class Dictionary<TKey, TValue> { public TValue Take(TKey key) => default; }
    public struct KeyValuePair<TKey, TValue> { public TKey Key { get; } public TValue Value { get; } }
}
namespace System.Linq { using System.Collections.Generic;
    public static class Enumerable {
        public static T FirstOrDefault<T>(this IEnumerable<T> source) => default;
        public static IEnumerable<T> Where<T>(this IEnumerable<T> source, Func<T, bool> fits) => null;
    }
}
";

fn world(text: &str) -> World {
    let files = [
        ("Main.cs", text),
        ("Order.cs", SHOP),
        ("Base.cs", BASE),
        ("Net.cs", NET),
    ];
    let files = files.map(|(path, text)| {
        let mut file = read(Path::new(path), text);
        file.builtin = path == "Net.cs";
        Arc::new(file)
    });
    World::new(files.to_vec()).with_spaces(vec!["System".into()])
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

/// The completions at `|` in a method.
fn inside(code: &str) -> Vec<String> {
    labels(&format!(
        "using System.Collections.Generic;\nusing System.Linq;\nusing Shop;\n\
         class Main {{ void Run(Order order, List<Order> all, Dictionary<int, Order> by) {{ {code} }} }}"
    ))
}

#[test]
fn a_file_is_read_with_all_it_declares() {
    let file = read(Path::new("Order.cs"), SHOP);
    let said: Vec<String> = file
        .decls
        .iter()
        .map(|d| format!("{:?} {} {}", d.kind, d.full, d.ty.as_deref().unwrap_or("-")))
        .collect();
    let expected = [
        "Class Shop.Order -",
        "Field lines List<Line>",
        "Constant Limit int",
        "Constant Least int",
        "Property Empty Order",
        "Property Id int",
        "Property Total decimal",
        "Field Changed EventHandler?",
        "Constructor Order -",
        "Method AddAsync Task<Line>",
        "Method Get T",
        "Enum Shop.Order.Mode -",
        "Case Slow -",
        "Case Fast -",
        "Class Shop.Line -",
        "Property Name string",
        "Property Price decimal",
        "Property Owner Order?",
        "Class Shop.Lines -",
        "Method First Line",
    ];
    assert_eq!(said, expected);
    let order = &file.decls[0];
    assert_eq!(order.bases, ["Base", "ICountable<Line>", "object"]);
    assert_eq!(order.attributes, ["Serializable"]);
    assert_eq!(order.doc, "An order of `Line`s.");
    assert_eq!(file.decls[9].doc, "Adds one.\n`line`: what to add");
    assert_eq!(file.decls[9].params[1].name, "count");
    assert!(file.decls[1].hidden && file.decls[4].is_static == Some(true));
    assert_eq!(file.decls[19].extends.as_deref(), Some("Order"));
    assert_eq!(file.imports[0].alias, None);
    assert_eq!(file.imports[1].alias.as_deref(), Some("Io"));
    assert_eq!(file.mistakes, []);
}

#[test]
fn members_are_completed_through_what_gives_them() {
    let order = inside("order.|");
    for name in [
        "Id", "Total", "AddAsync", "Get", "Describe", "Count", "ToString", "First",
    ] {
        assert!(order.contains(&name.to_string()), "{name} in {order:?}");
    }
    for name in ["lines", "Limit", "Empty", "Touch", "Mode"] {
        assert!(!order.contains(&name.to_string()), "{name} in {order:?}");
    }
    assert_eq!(inside("Order.E|"), ["Empty"]);
    assert_eq!(inside("Order.Empty.Descr|"), ["Describe"]);
    assert_eq!(inside("var one = new Order(1); one.Descr|"), ["Describe"]);
    assert_eq!(
        inside("var line = await order.AddAsync(null); line.|"),
        ["Name", "Price", "Owner", "ToString",]
    );
    assert_eq!(inside("order[0].P|"), Vec::<String>::new());
    assert_eq!(inside("order!.First()?.Pri|"), ["Price"]);
    assert_eq!(inside("order.Get<Line>(\"a\").Pri|"), ["Price"]);
    assert_eq!(
        inside("if (order is Order { Id: 1 } same) same.Descr|"),
        ["Describe"]
    );
    assert_eq!(inside("if (order is Line found) found.Pri|"), ["Price"]);
    assert_eq!(inside("\"a\".Trim|"), ["Trim"]);
    assert_eq!(inside("string.IsN|"), ["IsNullOrEmpty"]);
    assert_eq!(inside("var text = $\"{order.Descr|}\";"), ["Describe"]);
}

#[test]
fn types_in_angle_brackets_are_followed() {
    assert_eq!(inside("all.Find(1).Descr|"), ["Describe"]);
    assert_eq!(inside("all[0].Descr|"), ["Describe"]);
    let made = "var made = new List<Order> { new(1), new(2) }; made.Find(1).Descr|";
    assert_eq!(inside(made), ["Describe"]);
    assert_eq!(
        inside("foreach (var one in all) { one.Descr| }"),
        ["Describe"]
    );
    assert_eq!(inside("all.Where(one => one.Descr|)"), ["Describe"]);
    let chain = "all.Where(one => one.Id > 1).FirstOrDefault().Descr|";
    assert_eq!(inside(chain), ["Describe"]);
    assert_eq!(inside("by.Take(1).Descr|"), ["Describe"]);
    assert_eq!(
        inside("foreach (var pair in by) { pair.Value.Descr| }"),
        ["Describe"]
    );
    // Where its namespace is not known, what it adds is not offered.
    let text = "using System.Collections.Generic; class A { void B(List<int> all) { all.| } }";
    assert_eq!(labels(text), ["Add", "Count", "Find", "ToString"]);
}

#[test]
fn a_type_sees_what_is_its_own() {
    let own = SHOP.replace("await Task.Delay(1);", "li|;");
    assert!(labels(&own).contains(&"lines".to_string()));
    let this = labels(&SHOP.replace("await Task.Delay(1);", "this.|;"));
    assert!(this.contains(&"lines".to_string()) && this.contains(&"Touch".to_string()));
    let line = labels(&SHOP.replace("known.Price > 3", "known.|"));
    assert_eq!(line[..3], ["Name", "Price", "Owner"]);
}

#[test]
fn names_not_known_yet_are_imported() {
    let items = complete("using System;\n\nclass A { Repo| }");
    assert_eq!(items[0]["label"], "Repository");
    assert_eq!(items[0]["edits"][0]["insert"], "\nusing Store.Data;");
    let first = complete("class A { Repo| }");
    assert_eq!(first[0]["edits"][0]["insert"], "using Store.Data;\n\n");
    assert_eq!(labels("using Sto|"), ["Store"]);
    assert_eq!(labels("using Store.D|"), ["Data"]);
    // A new name is the user's.
    assert_eq!(inside("Order or|"), Vec::<String>::new());
    assert_eq!(inside("var or|"), Vec::<String>::new());
    assert_eq!(inside("// or|"), Vec::<String>::new());
    assert_eq!(inside("var a = \"or|\";"), Vec::<String>::new());
}

#[test]
fn a_name_leads_to_what_it_stands_for() {
    let text =
        "using Shop;\nclass A { void B(Order order) { var total = order.Total; new Order(1); } }";
    let world = world(text);
    let at = |word: &str| {
        let offset = text.rfind(word).expect("word") + 1;
        let place = service::definition(&world, offset)[0]["path"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let hover = service::hover(&world, offset);
        (
            place,
            hover["markdown"].as_str().unwrap_or_default().to_string(),
        )
    };
    let (path, hover) = at("Total");
    assert_eq!(path, "Order.cs");
    assert!(
        hover.contains("public decimal Total") && hover.contains("`Shop.Order`"),
        "{hover}"
    );
    assert!(at("Order(1").1.contains("public Order(int id)"));
    assert!(at("total =").1.contains("decimal total"));
}

#[test]
fn half_written_code_is_read_too() {
    for end in (0..SHOP.len()).filter(|end| SHOP.is_char_boundary(*end)) {
        let world = world(&SHOP[..end]);
        service::complete(&world, end);
        service::hover(&world, end);
        structure::analyze(world.current());
    }
}

#[test]
fn strings_directives_and_programs_are_told_apart() {
    let text = "#if DEBUG\nint a = 1;\n#else\nint b = 2; {\n#endif\n\
                var s = $\"a {b:N2} {{c}} {(x ? \"y\" : \"z\")}\" + @\"c:\\\" + \"\"\"\n { \"q\" }\n\"\"\";\n\
                char c = '\\'';\nvar f = 1.5 + 2.ToString();\n";
    let file = read(Path::new("a.cs"), text);
    assert_eq!(file.mistakes, []);
    let unused: Vec<&str> = file
        .extra
        .iter()
        .filter(|(_, style)| *style == "unused")
        .map(|(span, _)| span.of(text).trim())
        .collect();
    assert_eq!(unused, ["int b = 2; {"]);
    let raw = "\"\"\"\n { \"q\" }\n\"\"\"";
    let texts = file
        .tokens
        .iter()
        .filter(|t| t.kind == devforge_classes::TokenKind::Text);
    let texts: Vec<&str> = texts.map(|t| t.span.of(text)).collect();
    for part in ["\"y\"", "@\"c:\\\"", raw, "'\\''"] {
        assert!(texts.contains(&part), "{part} in {texts:?}");
    }
    let path = Path::new("a.cs");
    assert_eq!(starts(path, text), Some(1));
    assert_eq!(starts(path, SHOP), None);
    let main = "using System;\n\nclass P\n{\n    static void Main() { }\n}\n";
    assert_eq!(starts(path, main), Some(4));
    assert_eq!(
        starts(path, "using System;\nusing var a = Open();\n"),
        Some(1)
    );
    let global = read(path, "global using Xunit;\nusing System;\n");
    assert_eq!(everywhere(&global).collect::<Vec<_>>(), ["Xunit"]);
    assert!(global.decls.iter().all(|d| d.kind != Kind::Class));
}
