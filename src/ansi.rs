#![allow(dead_code)]
/// Fast, zero-regex byte-level ANSI escape sequence scanner and SGR helpers.
///
/// Matches the exact grammar previously handled by `ANSI_RE`:
/// - OSC: `\x1b][^\x07\x1b]*(\x07|\x1b\\)`
/// - DCS / SOS / PM / APC: `\x1b[PX^_][^\x07\x1b]*(\x07|\x1b\\)`
/// - CSI: `\x1b\[[0-9:;<=>?]*[ -/]*[@-~]`
/// - nF (charset etc.): `\x1b[ -/]+[0-~]`
/// - 2-byte escape: `\x1b[0-~]`

/// If `bytes[start]` is `0x1b` and starts a recognized ANSI escape sequence,
/// returns `Some(end)` (exclusive byte index). Otherwise returns `None`.
#[inline]
pub fn match_escape_at(bytes: &[u8], start: usize) -> Option<usize> {
  if start >= bytes.len() || bytes[start] != 0x1b {
    return None;
  }
  let mut i = start + 1;
  if i >= bytes.len() {
    return None;
  }
  let b = bytes[i];
  match b {
    b'[' => {
      // CSI: [0-9:;<=>?]* [ -/]* [@-~]
      i += 1;
      while i < bytes.len() && (0x30..=0x3f).contains(&bytes[i]) {
        i += 1;
      }
      while i < bytes.len() && (0x20..=0x2f).contains(&bytes[i]) {
        i += 1;
      }
      if i < bytes.len() && (0x40..=0x7e).contains(&bytes[i]) {
        Some(i + 1)
      } else {
        None
      }
    }
    b']' | b'P' | b'X' | b'^' | b'_' => {
      // OSC / DCS / SOS / PM / APC terminated by BEL (\x07) or ST (\x1b\\)
      i += 1;
      while i < bytes.len() {
        let c = bytes[i];
        if c == 0x07 {
          return Some(i + 1);
        }
        if c == 0x1b {
          if i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
            return Some(i + 2);
          }
          return None;
        }
        i += 1;
      }
      None
    }
    0x20..=0x2f => {
      // nF sequence: [ -/]+ [0-~]
      i += 1;
      while i < bytes.len() && (0x20..=0x2f).contains(&bytes[i]) {
        i += 1;
      }
      if i < bytes.len() && (0x30..=0x7e).contains(&bytes[i]) {
        Some(i + 1)
      } else {
        None
      }
    }
    0x30..=0x7e => {
      // 2-byte escape: [0-~]
      Some(i + 1)
    }
    _ => None,
  }
}

/// Iterator over `(start, end)` byte ranges of ANSI escape sequences in `s`.
pub struct AnsiIter<'a> {
  bytes: &'a [u8],
  pos: usize,
}

impl<'a> AnsiIter<'a> {
  #[inline]
  pub fn new(s: &'a str) -> Self {
    Self {
      bytes: s.as_bytes(),
      pos: 0,
    }
  }
}

impl<'a> Iterator for AnsiIter<'a> {
  type Item = (usize, usize);

  #[inline]
  fn next(&mut self) -> Option<Self::Item> {
    let bytes = self.bytes;
    let mut i = self.pos;
    while i < bytes.len() {
      // Fast jump to next ESC byte using slice search
      let rel = bytes[i..].iter().position(|&b| b == 0x1b)?;
      let esc = i + rel;
      if let Some(end) = match_escape_at(bytes, esc) {
        self.pos = end;
        return Some((esc, end));
      }
      i = esc + 1;
    }
    self.pos = bytes.len();
    None
  }
}

#[inline]
pub fn find_iter(s: &str) -> AnsiIter<'_> {
  AnsiIter::new(s)
}

/// Parse SGR parameters from `params` (between `\x1b[` and `m`) without heap allocations,
/// properly skipping 256-color (`;5;N`) and 24-bit RGB (`;2;R;G;B`) subparameters.
///
/// Calls `cb(code, full_sgr_token)` for each top-level SGR parameter.
/// For semicolon-separated extended colors (`38;5;N`, `38;2;R;G;B`, etc.), `full_sgr_token`
/// contains the entire extended color sub-sequence (e.g. `"38;2;10;20;30"`).
#[inline]
pub fn for_each_sgr_param<F>(params: &str, mut cb: F)
where
  F: FnMut(&str, &str),
{
  let bytes = params.as_bytes();
  let len = bytes.len();
  let mut start = 0;

  loop {
    let mut end = start;
    while end < len && bytes[end] != b';' {
      end += 1;
    }
    let tok = &params[start..end];
    let code = match tok.find(':') {
      Some(c) => &tok[..c],
      None => tok,
    };

    if (code == "38" || code == "48" || code == "58") && !tok.contains(':') && end < len {
      // Peek next token to check for "5" or "2"
      let next_start = end + 1;
      let mut next_end = next_start;
      while next_end < len && bytes[next_end] != b';' {
        next_end += 1;
      }
      let mode = &params[next_start..next_end];
      let extra_tokens = match mode {
        "5" => 2, // ;5;N
        "2" => 4, // ;2;R;G;B
        _ => 0,
      };
      if extra_tokens > 0 {
        let mut ext_end = next_end;
        let mut rem = extra_tokens - 1;
        while rem > 0 && ext_end < len {
          ext_end += 1; // skip ';'
          while ext_end < len && bytes[ext_end] != b';' {
            ext_end += 1;
          }
          rem -= 1;
        }
        cb(code, &params[start..ext_end]);
        if ext_end >= len {
          break;
        }
        start = ext_end + 1;
        continue;
      }
    }

    cb(code, tok);

    if end >= len {
      break;
    }
    start = end + 1;
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_find_iter_sequences() {
    let s = "hi \x1b[38;2;0;1;22mrgb\x1b[0m \x1b]8;id=1;https://a.b\x1b\\link\x1b]8;;\x1b\\ \x1b(Bplain";
    let spans: Vec<&str> = find_iter(s).map(|(a, b)| &s[a..b]).collect();
    assert_eq!(
      spans,
      vec![
        "\x1b[38;2;0;1;22m",
        "\x1b[0m",
        "\x1b]8;id=1;https://a.b\x1b\\",
        "\x1b]8;;\x1b\\",
        "\x1b(B",
      ]
    );
  }

  #[test]
  fn test_for_each_sgr_param_skips_rgb_values() {
    let mut seen = Vec::new();
    for_each_sgr_param("1;38;2;0;1;22;48;5;49;4", |code, full| {
      seen.push((code.to_string(), full.to_string()));
    });
    assert_eq!(
      seen,
      vec![
        ("1".to_string(), "1".to_string()),
        ("38".to_string(), "38;2;0;1;22".to_string()),
        ("48".to_string(), "48;5;49".to_string()),
        ("4".to_string(), "4".to_string()),
      ]
    );
  }

  #[test]
  fn test_for_each_sgr_param_empty_reset() {
    let mut seen = Vec::new();
    for_each_sgr_param("", |code, full| {
      seen.push((code.to_string(), full.to_string()));
    });
    assert_eq!(seen, vec![("".to_string(), "".to_string())]);
  }
}
