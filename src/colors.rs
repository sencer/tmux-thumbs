use termion::color;

fn parse_hex_rgb(color_name: &str) -> Option<(u8, u8, u8)> {
  let hex = color_name.strip_prefix('#')?;
  if hex.len() != 6 || !hex.is_ascii() {
    return None;
  }
  let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
  let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
  let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
  Some((r, g, b))
}

fn parse_ansi_val(color_name: &str) -> Option<u8> {
  if let Ok(ansi_val) = color_name.parse::<u8>() {
    return Some(ansi_val);
  }
  if let Some(rest) = color_name.strip_prefix("color") {
    if let Ok(ansi_val) = rest.parse::<u8>() {
      return Some(ansi_val);
    }
  }
  None
}

pub fn is_preserve_color(color_name: &str) -> bool {
  matches!(color_name, "preserve" | "keep")
}

pub fn get_color(color_name: &str) -> Box<dyn color::Color> {
  if let Some((r, g, b)) = parse_hex_rgb(color_name) {
    return Box::new(color::Rgb(r, g, b));
  }

  if let Some(ansi_val) = parse_ansi_val(color_name) {
    return Box::new(color::AnsiValue(ansi_val));
  }

  match color_name {
    "black" => Box::new(color::Black),
    "red" => Box::new(color::Red),
    "green" => Box::new(color::Green),
    "yellow" => Box::new(color::Yellow),
    "blue" => Box::new(color::Blue),
    "magenta" => Box::new(color::Magenta),
    "cyan" => Box::new(color::Cyan),
    "white" => Box::new(color::White),
    "bright-black" | "light-black" | "gray" | "grey" => Box::new(color::LightBlack),
    "bright-red" | "light-red" => Box::new(color::LightRed),
    "bright-green" | "light-green" => Box::new(color::LightGreen),
    "bright-yellow" | "light-yellow" => Box::new(color::LightYellow),
    "bright-blue" | "light-blue" => Box::new(color::LightBlue),
    "bright-magenta" | "light-magenta" => Box::new(color::LightMagenta),
    "bright-cyan" | "light-cyan" => Box::new(color::LightCyan),
    "bright-white" | "light-white" => Box::new(color::LightWhite),
    "default" | "preserve" | "keep" => Box::new(color::Reset),
    _ => panic!("Unknown color: {}", color_name),
  }
}

/// Returns the ANSI SGR 58 escape sequence to set underline color (supported by foot, tmux, kitty, etc.).
pub fn underline_color_seq(color_name: &str) -> String {
  if let Some((r, g, b)) = parse_hex_rgb(color_name) {
    return format!("\x1b[58;2;{};{};{}m", r, g, b);
  }

  if let Some(ansi_val) = parse_ansi_val(color_name) {
    return format!("\x1b[58;5;{}m", ansi_val);
  }

  let idx = match color_name {
    "black" => Some(0),
    "red" => Some(1),
    "green" => Some(2),
    "yellow" => Some(3),
    "blue" => Some(4),
    "magenta" => Some(5),
    "cyan" => Some(6),
    "white" => Some(7),
    "bright-black" | "light-black" | "gray" | "grey" => Some(8),
    "bright-red" | "light-red" => Some(9),
    "bright-green" | "light-green" => Some(10),
    "bright-yellow" | "light-yellow" => Some(11),
    "bright-blue" | "light-blue" => Some(12),
    "bright-magenta" | "light-magenta" => Some(13),
    "bright-cyan" | "light-cyan" => Some(14),
    "bright-white" | "light-white" => Some(15),
    "default" => return "\x1b[59m".to_string(),
    _ => panic!("Unknown underline color: {}", color_name),
  };

  format!("\x1b[58;5;{}m", idx.unwrap())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn match_color() {
    let text1 = println!("{}{}", color::Fg(&*get_color("green")), "foo");
    let text2 = println!("{}{}", color::Fg(color::Green), "foo");

    assert_eq!(text1, text2);
  }

  #[test]
  fn parse_rgb() {
    let text1 = format!("{}", color::Fg(&*get_color("#1b1cbf")));
    let text2 = format!("{}", color::Fg(color::Rgb(27, 28, 191)));

    assert_eq!(text1, text2);
  }

  #[test]
  fn parse_ansi() {
    let text1 = format!("{}", color::Fg(&*get_color("124")));
    let text2 = format!("{}", color::Fg(color::AnsiValue(124)));

    assert_eq!(text1, text2);
  }

  #[test]
  fn parse_ansi_color_prefix() {
    let text1 = format!("{}", color::Fg(&*get_color("color124")));
    let text2 = format!("{}", color::Fg(color::AnsiValue(124)));

    assert_eq!(text1, text2);
  }

  #[test]
  fn parse_underline_color() {
    assert_eq!(underline_color_seq("#ff6633"), "\x1b[58;2;255;102;51m");
    assert_eq!(underline_color_seq("yellow"), "\x1b[58;5;3m");
    assert_eq!(underline_color_seq("color214"), "\x1b[58;5;214m");
    assert_eq!(underline_color_seq("default"), "\x1b[59m");
  }

  #[test]
  #[should_panic]
  fn parse_invalid_rgb() {
    println!("{}{}", color::Fg(&*get_color("#1b1cbj")), "foo");
  }

  #[test]
  #[should_panic]
  fn no_match_color() {
    println!("{}{}", color::Fg(&*get_color("wat")), "foo");
  }
}
