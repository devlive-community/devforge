use std::sync::Arc;

use devforge_classes::structure;
use serde_json::Value;

use super::*;

const ORDER: &str = r##"# frozen_string_literal: true
require "json"

module Shop
  # What a customer buys.
  class Order < Base
    include Comparable
    LIMIT = 10
    attr_reader :items, :owner

    def initialize(price, owner: nil)
      @price = price
      @owner = Customer.new("a")
      @items = []
    end

    # What so many cost.
    # @return [Money]
    def total(count = 1)
      return 0 if count.zero?
      sum = [1, 2].map { |x| x / 2 }.sum
      while sum > 3 do sum -= 1 end
      text = <<~TEXT
        end #{count.succ} def
      TEXT
      text.empty? ? 1 : @price * count
    end

    def free? = @price == 0

    def self.build(*args)
      new(*args)
    end

    private

    def secret
      %w[end def].each do |word|
        puts "#{word} if" unless word =~ /end/
      end
    end
  end

  Point = Struct.new(:x, :y)
end
"##;

const OTHER: &str = "module Shop
  class Base
    def save; end
  end
  class Money
    def cents
    end
  end
  class Customer
    def greet(name)
    end
  end
end
";

fn world(text: &str) -> (World, usize) {
    let offset = text.find('|').expect("a place");
    let text = text.replacen('|', "", 1);
    let files = [
        ("main.rb", text.as_str()),
        ("order.rb", ORDER),
        ("other.rb", OTHER),
    ];
    let mut files: Vec<Arc<File>> = files
        .iter()
        .map(|(path, text)| Arc::new(read(Path::new(path), text)))
        .collect();
    let mut builtin = read(
        Path::new(""),
        "class String\n  def upcase(*)\n  end\nend\nclass Array\n  def first(*)\n  end\nend\ndef puts(*)\nend\n",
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
    let file = read(Path::new("order.rb"), ORDER);
    let shown: Vec<String> = file
        .decls
        .iter()
        .map(|decl| {
            let lines = decl.span.of(ORDER).matches('\n').count() + 1;
            let mark = if decl.guarded { "-" } else { "" };
            format!("{mark}{} {lines}", decl.full)
        })
        .collect();
    assert_eq!(
        shown,
        [
            "Shop 42",
            "Shop::Order 37",
            "LIMIT 1",
            "items 1",
            "owner 1",
            "initialize 5",
            "total 9",
            "free? 1",
            "build 3",
            "-secret 5",
            "Shop::Point 1",
            "x 1",
            "y 1"
        ]
    );
    let order = &file.decls[1];
    assert_eq!(order.bases, ["Base", "Comparable"]);
    assert_eq!(order.doc, "What a customer buys.");
    let total = &file.decls[6];
    assert_eq!(
        (total.ty.as_deref(), total.params[0].name.as_str()),
        (Some("Money"), "count")
    );
    assert_eq!(file.decls[8].is_static, Some(true));
    assert!(file.mistakes.is_empty(), "{:?}", file.mistakes);

    let shown = structure::analyze(&file);
    assert_eq!(
        shown["outline"][0]["children"][0]["children"][3]["name"],
        "initialize"
    );
}

#[test]
fn signs_with_several_meanings_are_told_apart() {
    let text = r##"class A
  def /(x); pid = $$
    unless x then [:/, :%] end
  end
  def store= store
    a = %Q{x #{store} }
    b = a.gsub(%r%#*%, '') / 2
  end
  def line?(line)
    /[']/ =~ line ? :a : b
  end
end
"##;
    let file = read(Path::new("a.rb"), text);
    let names: Vec<&str> = file.decls.iter().map(|decl| file.name(decl)).collect();
    assert_eq!(names, ["A", "/", "store=", "line?"]);
    assert_eq!(file.decls[0].span.end, text.len() - 1);
    assert!(file.mistakes.is_empty(), "{:?}", file.mistakes);
}

#[test]
fn half_written_files_are_read() {
    for end in (0..ORDER.len()).filter(|end| ORDER.is_char_boundary(*end)) {
        let file = read(Path::new("order.rb"), &ORDER[..end]);
        let _ = structure::analyze(&file);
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
fn members_are_completed_where_the_class_is_known() {
    let of = |text: &str| labels(text);
    assert_eq!(
        of("order = Shop::Order.new(1)\norder.|"),
        ["items", "owner", "total", "free?", "save"]
    );
    assert_eq!(of("Shop::Order.b|"), ["build"]);
    assert_eq!(of("Shop::Order.n|"), ["new"]);
    assert_eq!(
        of("order = Shop::Order.new(1)\norder.total(2).|"),
        ["cents"]
    );
    assert_eq!(of("order = Shop::Order.new(1)\norder.owner.|"), ["greet"]);
    assert_eq!(of("Shop::P|"), ["Point"]);
    assert_eq!(of("\"a\".|"), ["upcase"]);
    assert_eq!(of("puts \"#{Shop::Order.new(2).to|}\""), ["total"]);
    assert_eq!(of("x = [1]\nx.|"), ["first"]);
    // Of what is not known, by name.
    assert_eq!(of("def a(thing)\n  thing.tot|\nend"), ["total"]);
    assert_eq!(of("# order.|"), Vec::<String>::new());
    let bare = of("def a(price)\n  other = 1\n  p|\nend");
    assert_eq!(bare[0], "price");
    assert!(bare.contains(&"puts".to_string()), "{bare:?}");
    let own = of("class A\n  def run\n    @total = 1\n    ru|\n  end\nend");
    assert!(own.contains(&"run".to_string()), "{own:?}");
    assert_eq!(
        of("class A\n  def a\n    @total = 1\n  end\n  def b\n    @t|\n  end\nend"),
        ["@total"]
    );
}

#[test]
fn names_lead_to_what_they_stand_for() {
    assert_eq!(
        leads("order = Shop::Order.new(1)\norder.to|tal"),
        ["order.rb:19"]
    );
    assert_eq!(leads("Shop::Ord|er.build"), ["order.rb:6"]);
    assert_eq!(leads("Shop::Order.ne|w(1)"), ["order.rb:11"]);
    assert_eq!(leads("def a(x)\n  x.gre|et\nend"), ["other.rb:10"]);
    assert_eq!(leads("def a(x)\n  x|\nend"), ["main.rb:1"]);
    assert_eq!(leads("def a\nend\na|"), ["main.rb:1"]);
    assert_eq!(leads("pu|ts 1"), Vec::<String>::new());

    let (world, offset) = world("Shop::Order.new(1).tot|al");
    let names = Names {
        world: &world,
        type_of,
    };
    assert_eq!(
        names.hover(offset)["markdown"],
        "```ruby\ndef total(count = 1)\n```\n\n`Shop::Order`\n\nWhat so many cost.\n@return [Money]"
    );
}

#[test]
fn a_file_that_does_something_starts_there() {
    let line = |text: &str| starts(&read(Path::new("a.rb"), text));
    assert_eq!(
        line("require 'a'\n\nclass A\n  puts 1\nend\nA.new\n"),
        Some(5)
    );
    assert_eq!(line(ORDER), None);
}
