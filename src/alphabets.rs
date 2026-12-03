const ALPHABETS: [(&'static str, &'static str); 23] = [
  ("numeric", "1234567890"),
  ("abcd", "abcd"),
  ("foot", "sadfjklewcmpgh"),
  ("qwerty", "asdfqwerzxcvjklmiuopghtybn"),
  ("qwerty-homerow", "asdfjklgh"),
  ("qwerty-left-hand", "asdfqwerzcxv"),
  ("qwerty-right-hand", "jkluiopmyhn"),
  ("azerty", "qsdfazerwxcvjklmuiopghtybn"),
  ("azerty-homerow", "qsdfjkmgh"),
  ("azerty-left-hand", "qsdfazerwxcv"),
  ("azerty-right-hand", "jklmuiophyn"),
  ("qwertz", "asdfqweryxcvjkluiopmghtzbn"),
  ("qwertz-homerow", "asdfghjkl"),
  ("qwertz-left-hand", "asdfqweryxcv"),
  ("qwertz-right-hand", "jkluiopmhzn"),
  ("dvorak", "aoeuqjkxpyhtnsgcrlmwvzfidb"),
  ("dvorak-homerow", "aoeuhtnsid"),
  ("dvorak-left-hand", "aoeupqjkyix"),
  ("dvorak-right-hand", "htnsgcrlmwvz"),
  ("colemak", "arstqwfpzxcvneioluymdhgjbk"),
  ("colemak-homerow", "arstneiodh"),
  ("colemak-left-hand", "arstqwfpzxcv"),
  ("colemak-right-hand", "neioluymjhk"),
];

pub struct Alphabet<'a> {
  letters: &'a str,
}

impl<'a> Alphabet<'a> {
  fn new(letters: &'a str) -> Alphabet<'a> {
    Alphabet { letters }
  }

  pub fn hints(&self, matches: usize) -> Vec<String> {
    if matches == 0 {
      return Vec::new();
    }

    let letters: Vec<char> = self.letters.chars().collect();
    let mut expansion: Vec<String> = letters.iter().map(|c| c.to_string()).collect();
    let mut expanded_chunks: Vec<Vec<String>> = Vec::new();
    let mut expanded_len: usize = 0;

    while expansion.len() + expanded_len < matches {
      let prefix = match expansion.pop() {
        Some(p) => p,
        None => break,
      };
      let take_n = (matches - expansion.len() - expanded_len).min(letters.len());
      let mut sub = Vec::with_capacity(take_n);
      for &ch in letters.iter().take(take_n) {
        let mut s = String::with_capacity(prefix.len() + ch.len_utf8());
        s.push_str(&prefix);
        s.push(ch);
        sub.push(s);
      }
      expanded_len += sub.len();
      expanded_chunks.push(sub);
    }

    let keep = matches.saturating_sub(expanded_len);
    expansion.truncate(keep);
    expansion.reserve(expanded_len);
    for mut chunk in expanded_chunks.into_iter().rev() {
      expansion.append(&mut chunk);
    }
    expansion
  }
}

pub fn get_alphabet<'a>(alphabet_name: &'a str) -> Alphabet<'a> {
  if let Some(custom) = alphabet_name.strip_prefix("custom:") {
    if !custom.is_empty() {
      return Alphabet::new(custom);
    }
  }

  for &(name, letters) in &ALPHABETS {
    if name == alphabet_name {
      return Alphabet::new(letters);
    }
  }

  panic!("Unknown alphabet: {}", alphabet_name);
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn simple_matches() {
    let alphabet = Alphabet::new("abcd");
    let hints = alphabet.hints(3);
    assert_eq!(hints, ["a", "b", "c"]);
  }

  #[test]
  fn composed_matches() {
    let alphabet = Alphabet::new("abcd");
    let hints = alphabet.hints(6);
    assert_eq!(hints, ["a", "b", "c", "da", "db", "dc"]);
  }

  #[test]
  fn composed_matches_multiple() {
    let alphabet = Alphabet::new("abcd");
    let hints = alphabet.hints(8);
    assert_eq!(hints, ["a", "b", "ca", "cb", "da", "db", "dc", "dd"]);
  }

  #[test]
  fn composed_matches_max() {
    let alphabet = Alphabet::new("ab");
    let hints = alphabet.hints(8);
    assert_eq!(hints, ["aa", "ab", "ba", "bb"]);
  }

  #[test]
  fn foot_and_custom_alphabets() {
    let foot = get_alphabet("foot");
    assert_eq!(foot.hints(4), ["s", "a", "d", "f"]);

    let custom = get_alphabet("custom:xyz");
    assert_eq!(custom.hints(2), ["x", "y"]);
  }
}
