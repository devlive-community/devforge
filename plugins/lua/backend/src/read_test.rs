use std::sync::Arc;

use devforge_classes::structure;
use serde_json::Value;

use super::*;

const ORDER: &str = r#"-- What a customer buys.
local Order = {}
Order.__index = Order
Order.LIMIT = 10

local function check(x)
  if x then return true end
  for i = 1, 3 do print(i) end
end

--- Makes one.
function Order.new(price, owner)
  local self = setmetatable({}, Order)
  self.price = price
  self.owner = owner
  return self
end

--- What so many cost.
---@param count number
---@return Money
function Order:total(count)
  repeat count = count - 1 until count == 0
  return self.price * count .. [[ end ]] --[==[ function ]==]
end

Order.free = function(self) return self.price == 0 end

return Order
"#;

const OTHER: &str = "Money = { cents = 1, add = function(a, b) end }
Animal = {}
function Animal:speak() end
Dog = setmetatable({}, { __index = Animal })
function Dog:bark(loud) end
function greet(name) end
";

fn world(text: &str) -> (World, usize) {
    let offset = text.find('|').expect("a place");
    let text = text.replacen('|', "", 1);
    let files = [
        ("/w/main.lua", text.as_str()),
        ("/w/shop/order.lua", ORDER),
        ("/w/other.lua", OTHER),
        (
            "/w/kit/init.lua",
            "return { open = function(path) end, size = 3 }\n",
        ),
    ];
    let mut files: Vec<Arc<File>> = files
        .iter()
        .map(|(path, text)| Arc::new(read(Path::new(path), text)))
        .collect();
    let mut builtin = read(
        Path::new(""),
        "string = {}\nfunction string.upper(...) end\nfunction print(...) end\n",
    );
    builtin.builtin = true;
    files.push(Arc::new(builtin));
    (World::new(files), offset)
}

fn labels(text: &str) -> Vec<String> {
    let (world, offset) = world(text);
    let names = Names {
        world: &world,
        type_of,
    };
    let found = names.complete(offset);
    let items = found["items"].as_array().cloned().unwrap_or_default();
    let label = |item: &Value| item["label"].as_str().unwrap_or_default().to_string();
    items.iter().map(label).collect()
}

fn leads(text: &str) -> Vec<String> {
    let (world, offset) = world(text);
    let names = Names {
        world: &world,
        type_of,
    };
    let places = names.definition(offset);
    let shown = |place: &Value| {
        let path = place["path"].as_str().unwrap_or_default();
        let file = world.files.iter().find(|f| f.path == Path::new(path));
        let start = place["start"].as_u64().unwrap_or_default() as usize;
        let before = &file.expect("a file").text[..start];
        format!("{path}:{}", before.matches('\n').count() + 1)
    };
    let places = places.as_array().cloned().unwrap_or_default();
    places.iter().map(shown).collect()
}

#[test]
fn what_a_file_declares_is_read() {
    let file = read(Path::new("/w/shop/order.lua"), ORDER);
    let shown: Vec<String> = file
        .decls
        .iter()
        .map(|decl| {
            let lines = decl.span.of(ORDER).matches('\n').count() + 1;
            let params: Vec<&str> = decl.params.iter().map(|p| p.name.as_str()).collect();
            format!("{} {lines} {}", decl.full, params.join(","))
        })
        .collect();
    assert_eq!(
        shown,
        [
            "shop/order.lua:Order 26 ",
            "__index 1 ",
            "LIMIT 1 ",
            "new 6 price,owner",
            "price 1 ",
            "owner 1 ",
            "total 4 count",
            "free 1 self",
            "shop/order.lua:check 4 x",
        ]
    );
    assert_eq!(file.decls[0].doc, "What a customer buys.");
    assert_eq!(file.decls[3].doc, "Makes one.");
    assert_eq!(file.decls[6].ty.as_deref(), Some("Money"));
    assert!(file.mistakes.is_empty(), "{:?}", file.mistakes);
    let shown = structure::analyze(&file);
    assert_eq!(shown["outline"][0]["children"][2]["name"], "new");
}

#[test]
fn long_strings_and_numbers_are_told_apart() {
    let text = "a = \"\\z\n  end\\\n if\"\nb = 1 ..2 .. 0x1p-3 -- end\nfunction c() end";
    let file = read(Path::new("a.lua"), text);
    let words: Vec<&str> = (0..file.tokens.len()).map(|at| file.at(at)).collect();
    assert_eq!(words[..4], ["a", "=", "\"\\z\n  end\\\n if\"", "b"]);
    assert_eq!(words[5..10], ["1", "..", "2", "..", "0x1p-3"]);
    assert!(file.mistakes.is_empty());
}

#[test]
fn half_written_files_are_read() {
    for end in (0..ORDER.len()).filter(|end| ORDER.is_char_boundary(*end)) {
        let file = read(Path::new("order.lua"), &ORDER[..end]);
        let _ = (structure::analyze(&file), starts(&file));
        let world = World::new(vec![Arc::new(file)]);
        let names = Names {
            world: &world,
            type_of,
        };
        let _ = (
            names.complete(end),
            names.hover(end),
            names.definition(end / 2),
        );
    }
}

#[test]
fn members_are_completed_where_the_table_is_known() {
    let of = |text: &str| labels(text);
    let order = ["__index", "LIMIT", "new", "price", "owner", "total", "free"];
    assert_eq!(of("local Order = require(\"shop.order\")\nOrder.|"), order);
    assert_eq!(
        of("local Order = require 'shop.order'\nlocal one = Order.new(1)\none:|"),
        ["new", "total", "free"]
    );
    assert_eq!(
        of("local Order = require 'shop.order'\nlocal one = Order.new(1)\none:total(1).|"),
        ["cents", "add"]
    );
    assert_eq!(of("local kit = require('kit')\nkit.|"), ["open", "size"]);
    assert_eq!(of("Dog:|"), ["bark", "speak"]);
    assert_eq!(of("local a = 'x'\na:|"), ["upper"]);
    assert_eq!(of("local M = {}\nfunction M:a() self:|\nend"), ["a"]);
    // Of what is not known, by name.
    assert_eq!(of("local function a(thing)\n  thing:tot|\nend"), ["total"]);
    assert_eq!(of("-- Dog.|"), Vec::<String>::new());
    let bare = of("local function a(price)\n  local other = 1\n  pr|\nend");
    assert_eq!(bare[0], "price");
    assert!(bare.contains(&"print".to_string()), "{bare:?}");
    // Another file's own names are not known here.
    assert!(!of("che|").contains(&"check".to_string()));
    assert!(of("gre|").contains(&"greet".to_string()));
    // A name is known to the end of its block.
    assert!(!of("do local inner = 1 end\ninn|").contains(&"inner".to_string()));
}

#[test]
fn names_lead_to_what_they_stand_for() {
    assert_eq!(
        leads("local Order = require('shop.order')\nOrder.new(1):to|tal(2)"),
        ["/w/shop/order.lua:22"]
    );
    assert_eq!(leads("Do|g:bark()"), ["/w/other.lua:4"]);
    assert_eq!(leads("Dog:spe|ak()"), ["/w/other.lua:3"]);
    assert_eq!(leads("local x = 1\nprint(x|)"), ["/w/main.lua:1"]);
    assert_eq!(leads("gre|et('a')"), ["/w/other.lua:6"]);
    assert_eq!(leads("pri|nt(1)"), Vec::<String>::new());

    let (world, offset) = world("local O = require('shop.order')\nO.tot|al()");
    let names = Names {
        world: &world,
        type_of,
    };
    assert_eq!(
        names.hover(offset)["markdown"],
        "```lua\nfunction Order:total(count)\n```\n\n`shop/order.lua:Order`\n\nWhat so many cost.\n@param count number\n@return Money"
    );
}

#[test]
fn a_file_that_does_something_starts_there() {
    let line = |text: &str| starts(&read(Path::new("a.lua"), text));
    assert_eq!(
        line("local a = require 'a'\n\nfunction b()\n  a()\nend\nb()\n"),
        Some(5)
    );
    assert_eq!(line(ORDER), None);
}
