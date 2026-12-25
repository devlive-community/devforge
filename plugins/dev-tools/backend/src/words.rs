//! Names taken apart into their words and put together in another way.

/// The words of `text`: `userName`, `user_name`, `USER-NAME` and `HTTPServer2` alike.
pub fn words(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut words = vec![String::new()];
    for (at, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            words.push(String::new());
            continue;
        }
        let before = at.checked_sub(1).map(|at| chars[at]);
        let after = chars.get(at + 1);
        // `userName` before the N, `HTTPServer` before the S.
        let starts = c.is_uppercase()
            && before.is_some_and(|b| {
                b.is_lowercase() || b.is_numeric() || after.is_some_and(|a| a.is_lowercase())
            });
        if starts {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

fn upper_first(word: &str) -> String {
    let mut chars = word.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

pub fn pascal(text: &str) -> String {
    words(text).iter().map(|word| upper_first(word)).collect()
}

pub fn camel(text: &str) -> String {
    let words = words(text);
    let rest = words.iter().skip(1).map(|word| upper_first(word));
    words.first().cloned().into_iter().chain(rest).collect()
}

pub fn joined(text: &str, with: &str) -> String {
    words(text).join(with)
}
