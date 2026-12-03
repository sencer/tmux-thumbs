use regex::Regex;
use std::collections::HashMap;
use std::fmt;
use std::sync::OnceLock;

use crate::ansi;

#[cfg(test)]
pub fn visual_width(s: &str) -> usize {
  let mut width = 0;
  let mut last_end = 0;
  for (start, end) in ansi::find_iter(s) {
    width = add_segment_width(&s[last_end..start], width);
    last_end = end;
  }
  add_segment_width(&s[last_end..], width)
}

#[cfg(test)]
fn add_segment_width(segment: &str, mut width: usize) -> usize {
  for (i, part) in segment.split('\t').enumerate() {
    if i > 0 {
      width += 8 - (width % 8);
    }
    width += unicode_width::UnicodeWidthStr::width(part);
  }
  width
}

struct BuiltinPattern {
  name: &'static str,
  regex_str: &'static str,
  /// Cheap literal precheck: if this returns `false`, the regex cannot match `text`
  /// and we skip both compiling and running it.
  precheck: fn(&str) -> bool,
}

const BUILTIN_PATTERNS: [BuiltinPattern; 15] = [
  BuiltinPattern {
    name: "markdown_url",
    regex_str: r"\[[^]]*\]\(([^)]+)\)",
    precheck: |s| s.contains("]("),
  },
  BuiltinPattern {
    name: "url",
    regex_str: r#"(?:https?://|git@|git://|ssh://|ftp://|file:///)[^ \n<>"'`]+"#,
    precheck: |s| s.contains("://") || s.contains("git@"),
  },
  BuiltinPattern {
    name: "diff_summary",
    regex_str: r"diff --git a/([.\w\-@~\[\]]+?/[.\w\-@\[\]]++) b/([.\w\-@~\[\]]+?/[.\w\-@\[\]]++)",
    precheck: |s| s.contains("diff --git a/"),
  },
  BuiltinPattern {
    name: "diff_a",
    regex_str: r"--- a/([^ \n]+)",
    precheck: |s| s.contains("--- a/"),
  },
  BuiltinPattern {
    name: "diff_b",
    regex_str: r"\+\+\+ b/([^ \n]+)",
    precheck: |s| s.contains("+++ b/"),
  },
  BuiltinPattern {
    name: "docker",
    regex_str: r"sha256:([0-9a-f]{64})",
    precheck: |s| s.contains("sha256:"),
  },
  BuiltinPattern {
    name: "path",
    regex_str: r"(?:[.\w\-@$~\[\]]+)?(?:/[.\w\-@$\[\]]+)+",
    precheck: |s| s.contains('/'),
  },
  BuiltinPattern {
    name: "color",
    regex_str: r"#[0-9a-fA-F]{6}",
    precheck: |s| s.contains('#'),
  },
  BuiltinPattern {
    name: "uid",
    regex_str: r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
    precheck: |s| s.contains('-'),
  },
  BuiltinPattern {
    name: "ipfs",
    regex_str: r"Qm[0-9a-zA-Z]{44}",
    precheck: |s| s.contains("Qm"),
  },
  BuiltinPattern {
    name: "sha",
    regex_str: r"[0-9a-f]{7,40}",
    precheck: |_| true,
  },
  BuiltinPattern {
    name: "ip",
    regex_str: r"\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}",
    precheck: |s| s.contains('.'),
  },
  BuiltinPattern {
    name: "ipv6",
    regex_str: r"[a-fA-F0-9:]+:+[a-fA-F0-9:]+[%\w\d]+",
    precheck: |s| s.contains(':'),
  },
  BuiltinPattern {
    name: "address",
    regex_str: r"0x[0-9a-fA-F]+",
    precheck: |s| s.contains("0x"),
  },
  BuiltinPattern {
    name: "number",
    regex_str: r"[0-9]{4,}",
    precheck: |_| true,
  },
];

static BUILTIN_REGEX_CACHE: [OnceLock<Regex>; 15] = [const { OnceLock::new() }; 15];

#[inline]
fn get_builtin_regex(idx: usize) -> &'static Regex {
  BUILTIN_REGEX_CACHE[idx].get_or_init(|| Regex::new(BUILTIN_PATTERNS[idx].regex_str).unwrap())
}

#[derive(Clone)]
pub struct Match<'a> {
  pub x: i32,
  pub y: i32,
  pub visual_x: usize,
  pub pattern: &'a str,
  pub text: &'a str,
  pub hint: Option<String>,
}

impl<'a> fmt::Debug for Match<'a> {
  fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
    write!(
      f,
      "Match {{ x: {}, y: {}, visual_x: {}, pattern: {}, text: {}, hint: <{}> }}",
      self.x,
      self.y,
      self.visual_x,
      self.pattern,
      self.text,
      self.hint.as_deref().unwrap_or("<undefined>")
    )
  }
}

impl<'a> PartialEq for Match<'a> {
  fn eq(&self, other: &Match) -> bool {
    self.x == other.x && self.y == other.y
  }
}

pub struct State<'a> {
  pub lines: &'a Vec<&'a str>,
  pub line_widths: Vec<usize>,
  pub j: String,
  pub map: Vec<(i32, i32, usize)>,
  pub tab_stops: TabStops,
  alphabet: &'a str,
  regexp: &'a Vec<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TabStops {
  positions: Vec<usize>,
  interval: usize,
}

impl Default for TabStops {
  fn default() -> Self {
    TabStops::new(8)
  }
}

impl TabStops {
  pub fn new(width: usize) -> Self {
    let interval = if width == 0 { 8 } else { width };
    TabStops {
      positions: Vec::new(),
      interval,
    }
  }

  pub fn from_positions_str(s: &str) -> Self {
    let mut positions: Vec<usize> = s.split(',').filter_map(|p| p.trim().parse::<usize>().ok()).collect();
    positions.sort_unstable();
    positions.dedup();

    if positions.is_empty() {
      return TabStops::default();
    }

    let interval = positions
      .windows(2)
      .last()
      .map(|w| w[1].saturating_sub(w[0]))
      .filter(|&d| d > 0)
      .unwrap_or(8);

    TabStops { positions, interval }
  }

  pub fn next_tab(&self, col: usize) -> usize {
    if self.positions.is_empty() {
      return col + (self.interval - (col % self.interval));
    }

    if let Some(&pos) = self.positions.iter().find(|&&pos| pos > col) {
      pos
    } else {
      let last = *self.positions.last().unwrap();
      let diff = col.saturating_sub(last);
      last + ((diff / self.interval) + 1) * self.interval
    }
  }

  pub fn tab_width_at(&self, col: usize) -> usize {
    self.next_tab(col) - col
  }
}

impl<'a> State<'a> {
  #[allow(dead_code)]
  pub fn new(lines: &'a Vec<&'a str>, alphabet: &'a str, regexp: &'a Vec<&'a str>) -> State<'a> {
    Self::new_with_tabs(lines, alphabet, regexp, TabStops::default())
  }

  pub fn new_with_tabs(
    lines: &'a Vec<&'a str>,
    alphabet: &'a str,
    regexp: &'a Vec<&'a str>,
    tab_stops: TabStops,
  ) -> State<'a> {
    let total_bytes: usize = lines.iter().map(|l| l.len()).sum();
    let mut j = String::with_capacity(total_bytes + lines.len());
    let mut map = Vec::with_capacity(total_bytes + lines.len());
    let mut line_widths = Vec::with_capacity(lines.len());

    // Single pass: strip ANSI escapes via byte-level scanner, compute visual widths,
    // and populate `j` + byte-to-(line, char, visual_col) `map` simultaneously.
    for (v_line_index, v_line) in lines.iter().enumerate() {
      let mut char_count = 0usize;
      let mut visual_col = 0usize;
      let mut last_end = 0usize;
      let line_i32 = v_line_index as i32;

      let push_text_segment = |segment: &str,
                               char_count: &mut usize,
                               visual_col: &mut usize,
                               j: &mut String,
                               map: &mut Vec<(i32, i32, usize)>| {
        if segment.is_empty() {
          return;
        }
        // Fast path for pure ASCII printable segments (no tabs, no multibyte chars)
        if segment.is_ascii() && !segment.as_bytes().iter().any(|&b| b < 0x20 || b == 0x7f) {
          j.push_str(segment);
          let len = segment.len();
          map.reserve(len);
          for _ in 0..len {
            map.push((line_i32, *char_count as i32, *visual_col));
            *char_count += 1;
            *visual_col += 1;
          }
          return;
        }

        let mut iter = segment.char_indices().peekable();
        while let Some((byte_offset, ch)) = iter.next() {
          if ch == '\t' {
            let w = tab_stops.tab_width_at(*visual_col);
            map.push((line_i32, *char_count as i32, *visual_col));
            j.push(ch);
            *char_count += 1;
            *visual_col += w;
          } else if let Some(&(fe0f_offset, '\u{fe0f}')) = iter.peek() {
            let end_offset = fe0f_offset + '\u{fe0f}'.len_utf8();
            let w = unicode_width::UnicodeWidthStr::width(&segment[byte_offset..end_offset]);
            for _ in 0..ch.len_utf8() {
              map.push((line_i32, *char_count as i32, *visual_col));
            }
            j.push(ch);
            *char_count += 1;

            iter.next();
            for _ in 0..'\u{fe0f}'.len_utf8() {
              map.push((line_i32, *char_count as i32, *visual_col));
            }
            j.push('\u{fe0f}');
            *char_count += 1;
            *visual_col += w;
          } else {
            let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            for _ in 0..ch.len_utf8() {
              map.push((line_i32, *char_count as i32, *visual_col));
            }
            j.push(ch);
            *char_count += 1;
            *visual_col += w;
          }
        }
      };

      for (span_start, span_end) in ansi::find_iter(v_line) {
        push_text_segment(
          &v_line[last_end..span_start],
          &mut char_count,
          &mut visual_col,
          &mut j,
          &mut map,
        );
        char_count += v_line[span_start..span_end].chars().count();
        last_end = span_end;
      }
      push_text_segment(&v_line[last_end..], &mut char_count, &mut visual_col, &mut j, &mut map);

      line_widths.push(visual_col);
      j.push('\n');
      map.push((line_i32, char_count as i32, visual_col));
    }

    State {
      lines,
      line_widths,
      j,
      map,
      tab_stops,
      alphabet,
      regexp,
    }
  }

  #[allow(dead_code)]
  pub fn matches(&'a self, reverse: bool, unique: bool) -> Vec<Match<'a>> {
    self.matches_with_options(reverse, unique, false)
  }

  pub fn matches_with_options(&'a self, reverse: bool, unique: bool, no_default_patterns: bool) -> Vec<Match<'a>> {
    let mut matches = Vec::new();

    let custom_patterns = self
      .regexp
      .iter()
      .map(|regexp| ("custom", Regex::new(regexp).expect("Invalid custom regexp")))
      .collect::<Vec<_>>();

    struct RawMatch<'a, 'b> {
      start: usize,
      end: usize,
      pattern_name: &'a str,
      pattern: &'b Regex,
      text: &'a str,
      priority: usize,
    }

    let mut raw_matches = Vec::new();
    let mut priority = 0usize;

    for (name, pattern) in &custom_patterns {
      for m in pattern.find_iter(&self.j) {
        raw_matches.push(RawMatch {
          start: m.start(),
          end: m.end(),
          pattern_name: *name,
          pattern,
          text: m.as_str(),
          priority,
        });
      }
      priority += 1;
    }

    if !no_default_patterns {
      for (idx, bp) in BUILTIN_PATTERNS.iter().enumerate() {
        if !(bp.precheck)(&self.j) {
          priority += 1;
          continue;
        }
        let pattern = get_builtin_regex(idx);
        for m in pattern.find_iter(&self.j) {
          raw_matches.push(RawMatch {
            start: m.start(),
            end: m.end(),
            pattern_name: bp.name,
            pattern,
            text: m.as_str(),
            priority,
          });
        }
        priority += 1;
      }
    }

    raw_matches.sort_by(|a, b| {
      a.start
        .cmp(&b.start)
        .then(b.end.cmp(&a.end))
        .then(a.priority.cmp(&b.priority))
    });

    let mut last_end = 0;
    for rm in raw_matches {
      if rm.start < last_end {
        continue;
      }

      let captures: Vec<(&str, usize)> = if rm.pattern.captures_len() == 1 {
        vec![(rm.text, 0)]
      } else if let Some(captures) = rm.pattern.captures(rm.text) {
        if let Some(capture) = captures.name("match") {
          vec![(capture.as_str(), capture.start())]
        } else if captures.len() > 1 {
          captures
            .iter()
            .skip(1)
            .flatten()
            .map(|capture| (capture.as_str(), capture.start()))
            .collect()
        } else {
          vec![(rm.text, 0)]
        }
      } else {
        continue;
      };

      if rm.pattern_name != "bash" {
        for (subtext, substart) in captures.iter() {
          let subtext = if rm.pattern_name == "url" {
            trim_url_punctuation(subtext)
          } else {
            *subtext
          };
          if subtext.is_empty() {
            continue;
          }
          let j_match_start = rm.start + *substart;

          if j_match_start < self.map.len() {
            let (v_line, v_char, visual_x) = self.map[j_match_start];

            matches.push(Match {
              x: v_char,
              y: v_line,
              visual_x,
              pattern: rm.pattern_name,
              text: subtext,
              hint: None,
            });
          }
        }
      }

      last_end = rm.end;
    }

    let alphabet = super::alphabets::get_alphabet(self.alphabet);
    let mut hints = alphabet.hints(matches.len());

    if !reverse {
      hints.reverse();
    } else {
      matches.reverse();
      hints.reverse();
    }

    if unique {
      let mut previous: HashMap<&str, String> = HashMap::with_capacity(matches.len());

      for mat in &mut matches {
        if let Some(previous_hint) = previous.get(mat.text) {
          mat.hint = Some(previous_hint.clone());
        } else if let Some(hint) = hints.pop() {
          previous.insert(mat.text, hint.clone());
          mat.hint = Some(hint);
        }
      }
    } else {
      for mat in &mut matches {
        if let Some(hint) = hints.pop() {
          mat.hint = Some(hint);
        }
      }
    }

    if reverse {
      matches.reverse();
    }

    matches
  }
}

fn trim_url_punctuation(mut url: &str) -> &str {
  loop {
    let trimmed = url.trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?'));
    if let Some(without_paren) = trimmed.strip_suffix(')') {
      let open = without_paren.chars().filter(|&c| c == '(').count();
      let close = without_paren.chars().filter(|&c| c == ')').count();
      if close >= open {
        url = without_paren;
        continue;
      }
    }
    if let Some(without_bracket) = trimmed.strip_suffix(']') {
      let open = without_bracket.chars().filter(|&c| c == '[').count();
      let close = without_bracket.chars().filter(|&c| c == ']').count();
      if close >= open {
        url = without_bracket;
        continue;
      }
    }
    return trimmed;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn split(output: &str) -> Vec<&str> {
    output.split("\n").collect::<Vec<&str>>()
  }

  #[test]
  fn match_reverse() {
    let lines = split("lorem 127.0.0.1 lorem 255.255.255.255 lorem 127.0.0.1 lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 3);
    assert_eq!(results.first().unwrap().hint.clone().unwrap(), "a");
    assert_eq!(results.last().unwrap().hint.clone().unwrap(), "c");
  }

  #[test]
  fn match_unique() {
    let lines = split("lorem 127.0.0.1 lorem 255.255.255.255 lorem 127.0.0.1 lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, true);

    assert_eq!(results.len(), 3);
    assert_eq!(results.first().unwrap().hint.clone().unwrap(), "a");
    assert_eq!(results.last().unwrap().hint.clone().unwrap(), "a");
  }

  #[test]
  fn match_docker() {
    let lines = split("latest sha256:30557a29d5abc51e5f1d5b472e79b7e296f595abcf19fe6b9199dbbc809c6ff4 20 hours ago");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(
      results.get(0).unwrap().text,
      "30557a29d5abc51e5f1d5b472e79b7e296f595abcf19fe6b9199dbbc809c6ff4"
    );
  }

  #[test]
  fn match_bash() {
    let lines = split("path: \u{1b}[32m/var/log/nginx.log\u{1b}[m\npath: \u{1b}[32mtest/log/nginx-2.log:32\u{1b}[m folder/.nginx@4df2.log");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 3);
    assert_eq!(results.get(0).unwrap().text, "/var/log/nginx.log");
    assert_eq!(results.get(1).unwrap().text, "test/log/nginx-2.log");
    assert_eq!(results.get(2).unwrap().text, "folder/.nginx@4df2.log");
  }

  #[test]
  fn match_paths() {
    let lines = split("Lorem /tmp/foo/bar_lol, lorem\n Lorem /var/log/boot-strap.log lorem ../log/kern.log lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 3);
    assert_eq!(results.get(0).unwrap().text, "/tmp/foo/bar_lol");
    assert_eq!(results.get(1).unwrap().text, "/var/log/boot-strap.log");
    assert_eq!(results.get(2).unwrap().text, "../log/kern.log");
  }

  #[test]
  fn match_routes() {
    let lines = split("Lorem /app/routes/$routeId/$objectId, lorem\n Lorem /app/routes/$sectionId");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 2);
    assert_eq!(results.get(0).unwrap().text, "/app/routes/$routeId/$objectId");
    assert_eq!(results.get(1).unwrap().text, "/app/routes/$sectionId");
  }

  #[test]
  fn match_home() {
    let lines = split("Lorem ~/.gnu/.config.txt, lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(results.get(0).unwrap().text, "~/.gnu/.config.txt");
  }

  #[test]
  fn match_slugs() {
    let lines = split("Lorem dev/api/[slug]/foo, lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(results.get(0).unwrap().text, "dev/api/[slug]/foo");
  }

  #[test]
  fn match_uids() {
    let lines = split("Lorem ipsum 123e4567-e89b-12d3-a456-426655440000 lorem\n Lorem lorem lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
  }

  #[test]
  fn match_shas() {
    let lines = split("Lorem fd70b5695 5246ddf f924213 lorem\n Lorem 973113963b491874ab2e372ee60d4b4cb75f717c lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 4);
    assert_eq!(results.get(0).unwrap().text, "fd70b5695");
    assert_eq!(results.get(1).unwrap().text, "5246ddf");
    assert_eq!(results.get(2).unwrap().text, "f924213");
    assert_eq!(results.get(3).unwrap().text, "973113963b491874ab2e372ee60d4b4cb75f717c");
  }

  #[test]
  fn match_ips() {
    let lines = split("Lorem ipsum 127.0.0.1 lorem\n Lorem 255.255.10.255 lorem 127.0.0.1 lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 3);
    assert_eq!(results.get(0).unwrap().text, "127.0.0.1");
    assert_eq!(results.get(1).unwrap().text, "255.255.10.255");
    assert_eq!(results.get(2).unwrap().text, "127.0.0.1");
  }

  #[test]
  fn match_ipv6s() {
    let lines = split("Lorem ipsum fe80::2:202:fe4 lorem\n Lorem 2001:67c:670:202:7ba8:5e41:1591:d723 lorem fe80::2:1 lorem ipsum fe80:22:312:fe::1%eth0");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 4);
    assert_eq!(results.get(0).unwrap().text, "fe80::2:202:fe4");
    assert_eq!(results.get(1).unwrap().text, "2001:67c:670:202:7ba8:5e41:1591:d723");
    assert_eq!(results.get(2).unwrap().text, "fe80::2:1");
    assert_eq!(results.get(3).unwrap().text, "fe80:22:312:fe::1%eth0");
  }

  #[test]
  fn match_markdown_urls() {
    let lines = split("Lorem ipsum [link](https://github.io?foo=bar) ![](http://cdn.com/img.jpg) lorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 2);
    assert_eq!(results.get(0).unwrap().pattern, "markdown_url");
    assert_eq!(results.get(0).unwrap().text, "https://github.io?foo=bar");
    assert_eq!(results.get(1).unwrap().pattern, "markdown_url");
    assert_eq!(results.get(1).unwrap().text, "http://cdn.com/img.jpg");
  }

  #[test]
  fn match_urls() {
    let lines = split("Lorem ipsum https://www.rust-lang.org/tools. lorem\n Lorem (https://crates.io) lorem https://en.wikipedia.org/wiki/Rust_(programming_language) lorem ssh://github.io");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 4);
    assert_eq!(results.get(0).unwrap().text, "https://www.rust-lang.org/tools");
    assert_eq!(results.get(0).unwrap().pattern, "url");
    assert_eq!(results.get(1).unwrap().text, "https://crates.io");
    assert_eq!(results.get(1).unwrap().pattern, "url");
    assert_eq!(
      results.get(2).unwrap().text,
      "https://en.wikipedia.org/wiki/Rust_(programming_language)"
    );
    assert_eq!(results.get(2).unwrap().pattern, "url");
    assert_eq!(results.get(3).unwrap().text, "ssh://github.io");
    assert_eq!(results.get(3).unwrap().pattern, "url");
  }

  #[test]
  fn match_no_default_patterns() {
    let lines = split("127.0.0.1 99999 go/my-doc https://example.com");
    let custom = vec![r"(?:https?://\S+|go/[a-zA-Z0-9._-]+)"];
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches_with_options(false, false, true);

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].text, "go/my-doc");
    assert_eq!(results[1].text, "https://example.com");
  }

  #[test]
  fn match_addresses() {
    let lines = split("Lorem 0xfd70b5695 0x5246ddf lorem\n Lorem 0x973113tlorem");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 3);
    assert_eq!(results.get(0).unwrap().text, "0xfd70b5695");
    assert_eq!(results.get(1).unwrap().text, "0x5246ddf");
    assert_eq!(results.get(2).unwrap().text, "0x973113");
  }

  #[test]
  fn match_hex_colors() {
    let lines = split("Lorem #fd7b56 lorem #FF00FF\n Lorem #00fF05 lorem #abcd00 lorem #afRR00");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 4);
    assert_eq!(results.get(0).unwrap().text, "#fd7b56");
    assert_eq!(results.get(1).unwrap().text, "#FF00FF");
    assert_eq!(results.get(2).unwrap().text, "#00fF05");
    assert_eq!(results.get(3).unwrap().text, "#abcd00");
  }

  #[test]
  fn match_ipfs() {
    let lines = split("Lorem QmRdbNSxDJBXmssAc9fvTtux4duptMvfSGiGuq6yHAQVKQ lorem Qmfoobar");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(
      results.get(0).unwrap().text,
      "QmRdbNSxDJBXmssAc9fvTtux4duptMvfSGiGuq6yHAQVKQ"
    );
  }

  #[test]
  fn match_process_port() {
    let lines =
      split("Lorem 5695 52463 lorem\n Lorem 973113 lorem 99999 lorem 8888 lorem\n   23456 lorem 5432 lorem 23444");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 8);
  }

  #[test]
  fn match_diff_a() {
    let lines = split("Lorem lorem\n--- a/src/main.rs");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(results.get(0).unwrap().text, "src/main.rs");
  }

  #[test]
  fn match_diff_b() {
    let lines = split("Lorem lorem\n+++ b/src/main.rs");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(results.get(0).unwrap().text, "src/main.rs");
  }

  #[test]
  fn match_diff_summary() {
    let lines = split("diff --git a/samples/test1 b/samples/test2");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 2);
    assert_eq!(results.get(0).unwrap().text, "samples/test1");
    assert_eq!(results.get(1).unwrap().text, "samples/test2");
  }

  #[test]
  fn priority() {
    let lines = split("Lorem [link](http://foo.bar) ipsum CUSTOM-52463 lorem ISSUE-123 lorem\nLorem /var/fd70b569/9999.log 52463 lorem\n Lorem 973113 lorem 123e4567-e89b-12d3-a456-426655440000 lorem 8888 lorem\n  https://crates.io/23456/fd70b569 lorem");
    let custom = ["CUSTOM-[0-9]{4,}", "ISSUE-[0-9]{3}"].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 9);
    assert_eq!(results.get(0).unwrap().text, "http://foo.bar");
    assert_eq!(results.get(1).unwrap().text, "CUSTOM-52463");
    assert_eq!(results.get(2).unwrap().text, "ISSUE-123");
    assert_eq!(results.get(3).unwrap().text, "/var/fd70b569/9999.log");
    assert_eq!(results.get(4).unwrap().text, "52463");
    assert_eq!(results.get(5).unwrap().text, "973113");
    assert_eq!(results.get(6).unwrap().text, "123e4567-e89b-12d3-a456-426655440000");
    assert_eq!(results.get(7).unwrap().text, "8888");
    assert_eq!(results.get(8).unwrap().text, "https://crates.io/23456/fd70b569");
  }

  #[test]
  fn test_tab_stops_and_git_status() {
    let tabs_default = TabStops::default();
    assert_eq!(tabs_default.tab_width_at(0), 8);
    assert_eq!(tabs_default.tab_width_at(2), 6);

    let tabs_2 = TabStops::new(2);
    assert_eq!(tabs_2.tab_width_at(0), 2);
    assert_eq!(tabs_2.tab_width_at(1), 1);
    assert_eq!(tabs_2.tab_width_at(2), 2);

    let tabs_from_tmux = TabStops::from_positions_str("0,2,4,6,8,10,12,14");
    assert_eq!(tabs_from_tmux.tab_width_at(0), 2);
    assert_eq!(tabs_from_tmux.tab_width_at(1), 1);
    assert_eq!(tabs_from_tmux.tab_width_at(2), 2);
    assert_eq!(tabs_from_tmux.tab_width_at(14), 2);
    assert_eq!(tabs_from_tmux.tab_width_at(15), 1);

    // Git status modified line: \t\x1b[31mmodified:   bin/update-swaylock-theme\x1b[m
    let lines = split("\t\x1b[31mmodified:   bin/update-swaylock-theme\x1b[m");
    let custom = [].to_vec();

    // Default 8-space tabs:
    let state_8 = State::new_with_tabs(&lines, "abcd", &custom, tabs_default);
    let results_8 = state_8.matches(false, false);
    assert_eq!(results_8.len(), 1);
    assert_eq!(results_8[0].text, "bin/update-swaylock-theme");
    // Tab (8) + "modified:   " (12) = 20
    assert_eq!(results_8[0].visual_x, 20);

    // 2-column tabs (from `tabs -2`):
    let state_2 = State::new_with_tabs(&lines, "abcd", &custom, tabs_from_tmux);
    let results_2 = state_2.matches(false, false);
    assert_eq!(results_2.len(), 1);
    assert_eq!(results_2[0].text, "bin/update-swaylock-theme");
    // Tab (2) + "modified:   " (12) = 14 (stays in place!)
    assert_eq!(results_2[0].visual_x, 14);
  }

  #[test]
  fn test_visual_width() {
    assert_eq!(visual_width("hello"), 5);
    assert_eq!(visual_width("\x1b[31mhello\x1b[m"), 5);
    assert_eq!(visual_width("\x1b[1;31mhello\x1b[0m world"), 11);
    assert_eq!(visual_width("    \x1b[31mmodified:\x1b[m   "), 16);
    assert_eq!(visual_width("\t\x1b[31mmodified:\x1b[m    "), 21);
    assert_eq!(visual_width("a\t"), 8);
    // OSC 8 hyperlinks and charset designation escapes
    assert_eq!(
      visual_width(
        "\x1b]8;id=jkb4deb49e;file:///usr/local/google/home/sselcuk/.tmux.conf#L117\x1b\\~/.tmux.conf\x1b]8;;\x1b\\:"
      ),
      13
    );
    assert_eq!(visual_width("\x1b(B\x1b[mhello\x1b(0"), 5);
    // Literal \033 or \e in source code should not be stripped
    assert_eq!(visual_width(r"\033[0m"), 7);
    assert_eq!(visual_width(r"\e[31m"), 6);
    // Emoji with variation selector \u{fe0f}
    assert_eq!(visual_width("⚠️"), 2);
  }

  #[test]
  fn match_with_osc8_hyperlinks() {
    let lines = split("in your \x1b[4m\x1b]8;id=jkb4deb49e;file:///usr/local/google/home/sselcuk/.tmux.conf#L117\x1b\\~/.tmux.conf\x1b[0m\x1b]8;;\x1b\\:");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 1);
    assert_eq!(results[0].text, "~/.tmux.conf");
    assert_eq!(results[0].visual_x, 8);
  }

  #[test]
  fn no_false_positive_line_wrap() {
    let lines = split("check /usr/local/bin\n/var/log/syslog");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    assert_eq!(results.len(), 2);
    assert_eq!(results[0].text, "/usr/local/bin");
    assert_eq!(results[0].y, 0);
    assert_eq!(results[1].text, "/var/log/syslog");
    assert_eq!(results[1].y, 1);
  }

  #[test]
  fn test_no_line_join_across_boundaries() {
    let lines = split("\x1b[33mca2628a\x1b[39m statusbar: format GCal countdown as 'm' with red negative minutes, send 5m urgent notifications, and dedupe by time range\n\x1b[33mb828bec\x1b[39m use softlink for bg image");
    let custom = [].to_vec();
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);

    let texts: Vec<&str> = results.iter().map(|m| m.text).collect();
    assert!(texts.contains(&"ca2628a"), "ca2628a should be matched");
    assert!(texts.contains(&"b828bec"), "b828bec should be matched");
    assert!(
      !texts.contains(&"eb828bec"),
      "eb828bec should not be matched across line boundary"
    );
  }

  #[test]
  fn test_url_not_split_by_custom_path_regex() {
    let lines = split("origin    https://github.com/catgoose/nvim-colorizer.lua (fetch)");
    let custom =
      vec![r"~?/{0,3}(?:[\w.*${}:@+~%]+(?:[=\-][\w.*${}:@+~%]+)*/)+(?:[\w.*${}:@+~%]+(?:[?@=\-][\w.*${}:@+~%]*)*)?"];
    let state = State::new(&lines, "abcd", &custom);
    let results = state.matches(false, false);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].text, "https://github.com/catgoose/nvim-colorizer.lua");
  }
}
