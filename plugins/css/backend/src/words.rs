//! The words of CSS: properties and their values, at-rules and pseudo-classes. `data/css.json`
//! has them; its terms are in `data/README.txt`.

use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Word {
    pub name: String,
    pub about: String,
    pub syntax: String,
    /// Where MDN describes it.
    pub more: String,
    /// Not to be used any more, or never standard.
    pub old: bool,
    /// Often used.
    pub common: bool,
    /// Its value may be a color.
    pub color: bool,
    pub values: Vec<Word>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Words {
    pub properties: Vec<Word>,
    /// With their `@`.
    pub rules: Vec<Word>,
    /// With their colons.
    pub pseudos: Vec<Word>,
}

pub static WORDS: LazyLock<Words> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/css.json")).unwrap_or_else(|error| {
        eprintln!("devforge-css: the words of CSS cannot be read: {error}");
        Words::default()
    })
});

/// The values every property has.
pub const EVERYWHERE: &[&str] = &["inherit", "initial", "unset", "revert", "var()"];

pub const COLORS: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson currentColor cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkturquoise darkviolet deeppink deepskyblue dimgray dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow honeydew hotpink hsl() indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightpink lightsalmon lightseagreen lightskyblue lightslategray lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red rgb() rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue slategray snow springgreen steelblue tan teal thistle tomato transparent turquoise violet wheat white whitesmoke yellow yellowgreen";
