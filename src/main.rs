extern crate base64;
extern crate clap;
extern crate termion;

mod alphabets;
mod ansi;
mod colors;
mod state;
mod view;

use clap::parser::ValueSource;
use clap::{Arg, ArgAction, Command};
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

#[allow(dead_code)]
fn dbg(msg: &str) {
  let mut file = std::fs::OpenOptions::new()
    .append(true)
    .open("/tmp/thumbs.log")
    .expect("Unable to open log file");

  writeln!(&mut file, "{}", msg).expect("Unable to write log file");
}

fn app_args() -> clap::ArgMatches {
  Command::new("thumbs")
    .version(env!("CARGO_PKG_VERSION"))
    .about("A lightning fast version copy/pasting like vimium/vimperator")
    .arg(
      Arg::new("alphabet")
        .help("Sets the alphabet")
        .long("alphabet")
        .short('a')
        .num_args(1)
        .default_value("qwerty"),
    )
    .arg(
      Arg::new("format")
        .help("Specifies the out format for the picked hint. (%U: Upcase, %H: Hint)")
        .long("format")
        .short('f')
        .num_args(1)
        .default_value("%H"),
    )
    .arg(
      Arg::new("style")
        .help("UI style preset (default, foot)")
        .long("style")
        .num_args(1),
    )
    .arg(
      Arg::new("foreground_color")
        .help("Sets the foreground color for matches (or 'preserve' to keep original colors)")
        .long("fg-color")
        .num_args(1)
        .default_value("green"),
    )
    .arg(
      Arg::new("background_color")
        .help("Sets the background color for matches")
        .long("bg-color")
        .num_args(1)
        .default_value("black"),
    )
    .arg(
      Arg::new("hint_foreground_color")
        .help("Sets the foreground color for hints")
        .long("hint-fg-color")
        .num_args(1)
        .default_value("yellow"),
    )
    .arg(
      Arg::new("hint_background_color")
        .help("Sets the background color for hints")
        .long("hint-bg-color")
        .num_args(1)
        .default_value("black"),
    )
    .arg(
      Arg::new("multi_foreground_color")
        .help("Sets the foreground color for a multi selected item")
        .long("multi-fg-color")
        .num_args(1)
        .default_value("yellow"),
    )
    .arg(
      Arg::new("multi_background_color")
        .help("Sets the background color for a multi selected item")
        .long("multi-bg-color")
        .num_args(1)
        .default_value("black"),
    )
    .arg(
      Arg::new("select_foreground_color")
        .help("Sets the foreground color for selection")
        .long("select-fg-color")
        .num_args(1)
        .default_value("blue"),
    )
    .arg(
      Arg::new("select_background_color")
        .help("Sets the background color for selection")
        .long("select-bg-color")
        .num_args(1)
        .default_value("black"),
    )
    .arg(
      Arg::new("underline")
        .help("Underline matched text (single, double, curly, dotted, dashed, or flag)")
        .long("underline")
        .num_args(0..=1)
        .default_missing_value("single"),
    )
    .arg(
      Arg::new("underline_color")
        .help("Sets the underline color for matches (SGR 58)")
        .long("underline-color")
        .num_args(1),
    )
    .arg(
      Arg::new("no_hint_bold")
        .help("Disable bold styling on hint jump labels")
        .long("no-hint-bold")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("no_initial_select")
        .help("Only highlight the active selection once navigating with arrow keys or Tab")
        .long("no-initial-select")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("no_default_patterns")
        .help("Disable built-in patterns and match only custom --regexp patterns")
        .long("no-default-patterns")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("multi")
        .help("Enable multi-selection")
        .long("multi")
        .short('m')
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("reverse")
        .help("Reverse the order for assigned hints")
        .long("reverse")
        .short('r')
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("unique")
        .help("Don't show duplicated hints for the same match")
        .long("unique")
        .short('u')
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("position")
        .help("Hint position")
        .long("position")
        .default_value("left")
        .short('p')
        .num_args(1),
    )
    .arg(
      Arg::new("regexp")
        .help("Use this regexp as extra pattern to match")
        .long("regexp")
        .short('x')
        .num_args(1..)
        .action(ArgAction::Append),
    )
    .arg(
      Arg::new("contrast")
        .help("Put square brackets around hint for visibility")
        .long("contrast")
        .short('c')
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("faint")
        .help("Dim background text using faint attribute (keeps colors)")
        .long("faint")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("target")
        .help("Stores the hint in the specified path")
        .long("target")
        .short('t')
        .num_args(1),
    )
    .arg(
      Arg::new("input")
        .help("Read input from this file instead of stdin")
        .long("input")
        .short('i')
        .num_args(1),
    )
    .arg(
      Arg::new("alt_background_color")
        .help("Sets the alternate background color for rows")
        .long("alt-bg-color")
        .num_args(1),
    )
    .arg(
      Arg::new("dim_color")
        .help("Sets the foreground color for non-matched background text")
        .long("dim-color")
        .num_args(1),
    )
    .arg(
      Arg::new("tab_positions")
        .help("Sets the tab stop positions (comma-separated, from tmux #{pane_tabs})")
        .long("tab-positions")
        .num_args(1),
    )
    .arg(
      Arg::new("tab_width")
        .help("Sets the tab width (default 8)")
        .long("tab-width")
        .num_args(1),
    )
    .arg(
      Arg::new("ready_file")
        .help("Wait until this marker file exists before rendering (used by tmux-thumbs)")
        .long("ready-file")
        .num_args(1),
    )
    .arg(
      Arg::new("expected_size")
        .help("Wait briefly for terminal WxH size after ready-file appears (used by tmux-thumbs)")
        .long("expected-size")
        .num_args(1),
    )
    .arg(
      Arg::new("no_alt_screen")
        .help("Render directly on the current screen without entering alternate screen")
        .long("no-alt-screen")
        .action(ArgAction::SetTrue),
    )
    .get_matches()
}

fn parse_expected_size(s: &str) -> Option<(u16, u16)> {
  let (w, h) = s.split_once('x')?;
  Some((w.parse().ok()?, h.parse().ok()?))
}

fn wait_until_ready(ready_file: Option<&str>, expected_size: Option<(u16, u16)>) {
  let Some(ready_path) = ready_file else {
    return;
  };
  let path = Path::new(ready_path);
  let start = Instant::now();
  let ready_timeout = Duration::from_millis(250);

  while !path.exists() {
    if start.elapsed() >= ready_timeout {
      return;
    }
    std::thread::sleep(Duration::from_micros(500));
  }

  if let Some((exp_w, exp_h)) = expected_size {
    let size_start = Instant::now();
    let size_timeout = Duration::from_millis(60);
    while size_start.elapsed() < size_timeout {
      if let Ok((w, h)) = termion::terminal_size() {
        if w == exp_w && h == exp_h {
          break;
        }
      }
      std::thread::sleep(Duration::from_micros(500));
    }
  }
}

fn is_cli_set(args: &clap::ArgMatches, id: &str) -> bool {
  args.value_source(id) == Some(ValueSource::CommandLine)
}

fn main() {
  let args = app_args();
  let format = args.get_one::<String>("format").unwrap();
  let foot_style = args.get_one::<String>("style").map(|s| s.as_str()) == Some("foot");

  let alphabet = if foot_style && !is_cli_set(&args, "alphabet") {
    "foot"
  } else {
    args.get_one::<String>("alphabet").unwrap().as_str()
  };

  let position = args.get_one::<String>("position").unwrap().as_str();
  let target = args.get_one::<String>("target").map(|s| s.as_str());
  let multi = args.get_flag("multi");
  let reverse = args.get_flag("reverse");
  let unique = args.get_flag("unique");
  let contrast = args.get_flag("contrast");
  let faint = args.get_flag("faint") || foot_style;
  let no_default_patterns = args.get_flag("no_default_patterns");
  let regexp = if let Some(items) = args.get_many::<String>("regexp") {
    items.map(|s| s.as_str()).collect::<Vec<_>>()
  } else {
    Vec::new()
  };

  let fg_name = if foot_style && !is_cli_set(&args, "foreground_color") {
    "preserve"
  } else {
    args.get_one::<String>("foreground_color").unwrap().as_str()
  };
  let bg_name = if foot_style && !is_cli_set(&args, "background_color") {
    "default"
  } else {
    args.get_one::<String>("background_color").unwrap().as_str()
  };
  let hint_fg_name = if foot_style && !is_cli_set(&args, "hint_foreground_color") {
    "black"
  } else {
    args.get_one::<String>("hint_foreground_color").unwrap().as_str()
  };
  let hint_bg_name = if foot_style && !is_cli_set(&args, "hint_background_color") {
    "yellow"
  } else {
    args.get_one::<String>("hint_background_color").unwrap().as_str()
  };

  let preserve_match_fg = colors::is_preserve_color(fg_name);
  let foreground_color = colors::get_color(fg_name);
  let background_color = colors::get_color(bg_name);
  let alt_background_color = args
    .get_one::<String>("alt_background_color")
    .map(|c| colors::get_color(c.as_str()));
  let dim_color = args
    .get_one::<String>("dim_color")
    .map(|c| colors::get_color(c.as_str()));
  let hint_foreground_color = colors::get_color(hint_fg_name);
  let hint_background_color = colors::get_color(hint_bg_name);
  let select_foreground_color = colors::get_color(args.get_one::<String>("select_foreground_color").unwrap());
  let select_background_color = colors::get_color(args.get_one::<String>("select_background_color").unwrap());
  let multi_foreground_color = colors::get_color(args.get_one::<String>("multi_foreground_color").unwrap());
  let multi_background_color = colors::get_color(args.get_one::<String>("multi_background_color").unwrap());

  let underline_seq = if let Some(u) = args.get_one::<String>("underline") {
    view::parse_underline_style(u.as_str())
  } else if foot_style {
    view::parse_underline_style("single")
  } else {
    None
  };

  let underline_color_seq = if let Some(c) = args.get_one::<String>("underline_color") {
    Some(colors::underline_color_seq(c.as_str()))
  } else if foot_style && underline_seq.is_some() {
    Some(colors::underline_color_seq("yellow"))
  } else {
    None
  };

  let view_options = view::ViewOptions {
    preserve_match_fg,
    bg_is_default: bg_name == "default",
    underline_seq,
    underline_color_seq,
    hint_bold: !args.get_flag("no_hint_bold"),
    select_on_nav: args.get_flag("no_initial_select") || foot_style,
    no_default_patterns,
    no_alt_screen: args.get_flag("no_alt_screen"),
  };

  let input_file = args.get_one::<String>("input").map(|s| s.as_str());

  let output = if let Some(path) = input_file {
    std::fs::read_to_string(path).expect("Unable to read input file")
  } else {
    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut out = String::new();
    handle.read_to_string(&mut out).unwrap();
    out
  };

  let lines = output.split('\n').collect::<Vec<&str>>();

  let tab_stops = if let Some(width_str) = args.get_one::<String>("tab_width") {
    let w = width_str.parse::<usize>().unwrap_or(8);
    state::TabStops::new(w)
  } else if let Some(positions_str) = args.get_one::<String>("tab_positions") {
    state::TabStops::from_positions_str(positions_str)
  } else {
    state::TabStops::default()
  };

  // Build state & run pattern matching BEFORE waiting on ready_file so CPU work
  // overlaps completely with tmux's swap-pane / resize-pane!
  let state = state::State::new_with_tabs(&lines, alphabet, &regexp, tab_stops);

  let ready_file = args.get_one::<String>("ready_file").map(|s| s.as_str());
  let expected_size = args
    .get_one::<String>("expected_size")
    .and_then(|s| parse_expected_size(s.as_str()));

  let selected = {
    let mut viewbox = view::View::new_with_options(
      &state,
      multi,
      reverse,
      unique,
      contrast,
      faint,
      position,
      select_foreground_color,
      select_background_color,
      multi_foreground_color,
      multi_background_color,
      foreground_color,
      background_color,
      alt_background_color,
      dim_color,
      hint_foreground_color,
      hint_background_color,
      view_options,
    );

    wait_until_ready(ready_file, expected_size);
    viewbox.present()
  };

  if !selected.is_empty() {
    let output = selected
      .iter()
      .map(|(text, upcase)| {
        let upcase_value = if *upcase { "true" } else { "false" };

        let mut output = format.to_string();

        output = str::replace(&output, "%U", upcase_value);
        output = str::replace(&output, "%H", text.as_str());
        output
      })
      .collect::<Vec<_>>()
      .join("\n");

    if let Some(target) = target {
      let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(target)
        .expect("Unable to open the target file");

      file.write_all(output.as_bytes()).unwrap();
    } else {
      print!("{}", output);
    }
  } else {
    ::std::process::exit(1);
  }
}
