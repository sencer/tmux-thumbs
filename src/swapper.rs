mod ansi;

use clap::parser::ValueSource;
use clap::{Arg, ArgAction, Command};
use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

trait Executor {
  fn execute(&mut self, args: Vec<String>) -> String;
  fn execute_with_stderr(&mut self, args: Vec<String>) -> (bool, String, String) {
    (true, self.execute(args), String::new())
  }
  #[allow(dead_code)]
  fn last_executed(&self) -> Option<Vec<String>>;
}

struct RealShell {
  executed: Option<Vec<String>>,
}

impl RealShell {
  fn new() -> RealShell {
    RealShell { executed: None }
  }
}

impl Executor for RealShell {
  fn execute(&mut self, args: Vec<String>) -> String {
    self.execute_with_stderr(args).1
  }

  fn execute_with_stderr(&mut self, args: Vec<String>) -> (bool, String, String) {
    let execution = std::process::Command::new(args[0].as_str())
      .args(&args[1..])
      .output()
      .expect("Couldn't run it");

    let success = execution.status.success();
    self.executed = Some(args);

    let output: String = String::from_utf8_lossy(&execution.stdout).into();
    let stderr: String = String::from_utf8_lossy(&execution.stderr).into();

    (success, output.trim_end().to_string(), stderr.trim_end().to_string())
  }

  fn last_executed(&self) -> Option<Vec<String>> {
    self.executed.clone()
  }
}

fn current_user() -> String {
  std::env::var("USER")
    .or_else(|_| std::env::var("USERNAME"))
    .unwrap_or_else(|_| {
      let output = std::process::Command::new("id").args(&["-un"]).output();
      match output {
        Ok(out) => String::from_utf8_lossy(&out.stdout).trim().to_string(),
        Err(_) => "".to_string(),
      }
    })
}

fn user_tmp_path(prefix: &str, suffix: &str) -> String {
  let user = current_user();
  if user.is_empty() {
    format!("/tmp/{}{}", prefix, suffix)
  } else {
    format!("/tmp/{}-{}{}", prefix, user, suffix)
  }
}

fn shell_quote(s: &str) -> String {
  format!("'{}'", s.replace('\'', "'\\''"))
}

#[allow(dead_code)]
fn dbg(msg: &str) {
  let mut file = std::fs::OpenOptions::new()
    .create(true)
    .write(true)
    .append(true)
    .open(user_tmp_path("thumbs", ".log"))
    .expect("Unable to open log file");

  writeln!(&mut file, "{}", msg).expect("Unable to write log file");
}

fn parse_option_line(line: &str) -> Option<(String, String)> {
  if !line.starts_with("@thumbs-") {
    return None;
  }
  let line = line.trim();
  if let Some(space_idx) = line.find(|c: char| c.is_whitespace()) {
    let name = &line["@thumbs-".len()..space_idx];
    let mut value = line[space_idx..].trim().to_string();

    if (value.starts_with('"') && value.ends_with('"')) || (value.starts_with('\'') && value.ends_with('\'')) {
      value.remove(0);
      value.pop();
      value = value.replace("\\\"", "\"").replace("\\\\", "\\").replace("\\~", "~");
    }
    return Some((name.to_string(), value));
  }
  None
}

fn trim_captured_line(line: &str) -> String {
  let line = line.trim_end_matches(|c: char| c == ' ' || c == '\t');
  if line.is_empty() {
    return String::new();
  }

  let mut has_active_bg = false;
  let mut had_any_escape = false;
  let mut last_meaningful_end = 0;
  let mut ended_with_sgr = false;

  let bytes = line.as_bytes();
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == 0x1b {
      had_any_escape = true;
      let start = i;
      i += 1;
      if i < bytes.len() && bytes[i] == b'[' {
        i += 1;
        let params_start = i;
        while i < bytes.len() && (bytes[i] < 0x40 || bytes[i] > 0x7e) {
          i += 1;
        }
        if i < bytes.len() {
          let final_byte = bytes[i];
          i += 1;
          if final_byte == b'm' {
            let params = &line[params_start..i - 1];
            ansi::for_each_sgr_param(params, |code, _full| {
              if code == "48" {
                has_active_bg = true;
              } else if code == "38" || code == "58" {
                // Extended fg/underline color already consumed by for_each_sgr_param
              } else if code.is_empty() {
                has_active_bg = false;
              } else if let Ok(n) = code.parse::<u16>() {
                if n == 0 || n == 27 || n == 49 {
                  has_active_bg = false;
                } else if n == 7 || (40..=47).contains(&n) || (100..=107).contains(&n) {
                  has_active_bg = true;
                }
              }
            });
            if last_meaningful_end > 0 && last_meaningful_end == start && !has_active_bg {
              last_meaningful_end = i;
              ended_with_sgr = true;
            }
          }
        }
      } else if i < bytes.len()
        && (bytes[i] == b']' || bytes[i] == b'P' || bytes[i] == b'X' || bytes[i] == b'^' || bytes[i] == b'_')
      {
        i += 1;
        while i < bytes.len() {
          if bytes[i] == 0x07 {
            i += 1;
            break;
          }
          if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
            i += 2;
            break;
          }
          i += 1;
        }
        if last_meaningful_end > 0 && last_meaningful_end == start {
          last_meaningful_end = i;
        }
      } else {
        while i < bytes.len() && (0x20..=0x2f).contains(&bytes[i]) {
          i += 1;
        }
        if i < bytes.len() {
          i += 1;
        }
      }
    } else {
      let ch = line[i..].chars().next().unwrap();
      let ch_len = ch.len_utf8();
      i += ch_len;
      if (ch != ' ' && ch != '\t') || has_active_bg {
        last_meaningful_end = i;
        ended_with_sgr = false;
      }
    }
  }

  if last_meaningful_end == 0 {
    return String::new();
  }
  if last_meaningful_end == line.len() {
    return line.to_string();
  }
  let mut out = line[..last_meaningful_end].to_string();
  if had_any_escape && !ended_with_sgr {
    out.push_str("\x1b[0m");
  }
  out
}

#[derive(Default, Clone)]
pub struct CliOverrides {
  pub command_set: bool,
  pub upcase_command_set: bool,
  pub multi_command_set: bool,
  pub style: Option<String>,
  pub alphabet: Option<String>,
  pub position: Option<String>,
  pub fg_color: Option<String>,
  pub bg_color: Option<String>,
  pub hint_fg_color: Option<String>,
  pub hint_bg_color: Option<String>,
  pub underline: Option<String>,
  pub underline_color: Option<String>,
  pub no_default_patterns: bool,
  pub no_initial_select: bool,
  pub no_hint_bold: bool,
  pub no_popup: bool,
  pub regexps: Vec<String>,
}

pub struct Swapper<'a> {
  executor: Box<&'a mut dyn Executor>,
  dir: String,
  command: String,
  upcase_command: String,
  multi_command: String,
  osc52: bool,
  overrides: CliOverrides,
  active_pane_id: Option<String>,
  active_pane_height: Option<i32>,
  active_pane_width: Option<i32>,
  active_pane_scroll_position: Option<i32>,
  active_pane_zoomed: Option<bool>,
  active_window_id: Option<String>,
  active_pane_tabs: Option<String>,
  thumbs_pane_id: Option<String>,
  content: Option<String>,
  signal: String,
  captured_log_path: String,
  tmp_last_path: String,
  ready_path: String,
  prepared_args: Option<Vec<String>>,
  use_popup: bool,
}

impl<'a> Swapper<'a> {
  #[cfg(test)]
  fn new(
    executor: Box<&'a mut dyn Executor>,
    dir: String,
    command: String,
    upcase_command: String,
    multi_command: String,
    osc52: bool,
  ) -> Swapper<'a> {
    Self::new_with_overrides(
      executor,
      dir,
      command,
      upcase_command,
      multi_command,
      osc52,
      CliOverrides::default(),
    )
  }

  fn new_with_overrides(
    executor: Box<&'a mut dyn Executor>,
    dir: String,
    command: String,
    upcase_command: String,
    multi_command: String,
    osc52: bool,
    overrides: CliOverrides,
  ) -> Swapper<'a> {
    let since_the_epoch = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .expect("Time went backwards");
    let pid = std::process::id();
    let signal = format!("thumbs-finished-{}-{}", pid, since_the_epoch.as_nanos());
    let captured_log_path = user_tmp_path("thumbs-captured", &format!("-{}.log", pid));
    let tmp_last_path = user_tmp_path("thumbs-last", &format!("-{}", pid));
    let ready_path = user_tmp_path("thumbs-ready", &format!("-{}", pid));

    let use_popup = !overrides.no_popup;
    Swapper {
      executor,
      dir,
      command,
      upcase_command,
      multi_command,
      osc52,
      overrides,
      active_pane_id: None,
      active_pane_height: None,
      active_pane_width: None,
      active_pane_scroll_position: None,
      active_pane_zoomed: None,
      active_window_id: None,
      active_pane_tabs: None,
      thumbs_pane_id: None,
      content: None,
      signal,
      captured_log_path,
      tmp_last_path,
      ready_path,
      prepared_args: None,
      use_popup,
    }
  }

  fn read_options(&mut self) -> String {
    #[cfg(not(test))]
    {
      let user = current_user();
      let file_path = format!("/tmp/thumbs-options-{}.txt", user);

      if !user.is_empty() {
        if let Ok(content) = std::fs::read_to_string(&file_path) {
          return content;
        }
      }
    }

    // Fallback to tmux show -g (always used in tests for hermeticity)
    let options_command = vec!["tmux", "show", "-g"];
    let params: Vec<String> = options_command.iter().map(|arg| arg.to_string()).collect();
    self.executor.execute(params)
  }

  pub fn capture_active_pane(&mut self) -> bool {
    let active_command = vec![
      "tmux",
      "display-message",
      "-p",
      "#{pane_id}:#{?pane_in_mode,1,0}:#{pane_height}:#{scroll_position}:#{window_zoomed_flag}:#{@thumbs-active}:#{pane_current_command}:#{window_id}:#{pane_width}:#{pane_tabs}",
    ];

    let output = self
      .executor
      .execute(active_command.iter().map(|arg| arg.to_string()).collect());

    let chunks: Vec<&str> = output.split(':').collect();

    let is_thumbs_active = chunks.get(5).copied().unwrap_or("");
    let pane_cmd = chunks.get(6).copied().unwrap_or("");

    if is_thumbs_active == "1" || pane_cmd == "thumbs" || pane_cmd == "tmux-thumbs" {
      return false;
    }

    let pane_id = chunks.get(0).unwrap();

    self.active_pane_id = Some(pane_id.to_string());

    let pane_height = chunks.get(2).unwrap().parse().expect("Unable to retrieve pane height");

    self.active_pane_height = Some(pane_height);

    if chunks.get(1).unwrap().to_string() == "1" {
      let pane_scroll_position = chunks.get(3).unwrap().parse().expect("Unable to retrieve pane scroll");

      self.active_pane_scroll_position = Some(pane_scroll_position);
    }

    let zoomed_pane = *chunks.get(4).expect("Unable to retrieve zoom pane property") == "1";

    self.active_pane_zoomed = Some(zoomed_pane);

    let window_id = chunks.get(7).expect("Unable to retrieve window id");
    self.active_window_id = Some(window_id.to_string());

    let pane_width = chunks.get(8).and_then(|w| w.parse().ok()).unwrap_or(80);
    self.active_pane_width = Some(pane_width);

    let pane_tabs = chunks.get(9).copied().filter(|s| !s.is_empty()).map(|s| s.to_string());
    self.active_pane_tabs = pane_tabs;

    true
  }

  fn prepare_thumbs_invocation(&mut self) -> Vec<String> {
    if let Some(ref args) = self.prepared_args {
      return args.clone();
    }

    let options = self.read_options();
    let lines: Vec<&str> = options.split('\n').collect();

    let cli_style_override = self.overrides.style.is_some();
    let cli_exclusive_regexps = self.overrides.no_default_patterns && !self.overrides.regexps.is_empty();

    let mut raw_args: Vec<String> = Vec::new();

    for line in lines {
      if let Some((name, value)) = parse_option_line(line) {
        match name.as_str() {
          "command" => {
            if !self.overrides.command_set {
              self.command = value;
            }
          }
          "upcase-command" => {
            if !self.overrides.upcase_command_set {
              self.upcase_command = value;
            }
          }
          "multi-command" => {
            if !self.overrides.multi_command_set {
              self.multi_command = value;
            }
          }
          "osc52" => self.osc52 = value == "1" || value == "true",
          "popup" => {
            if !self.overrides.no_popup {
              self.use_popup = value != "0" && value != "false";
            }
          }
          "reverse"
          | "unique"
          | "contrast"
          | "faint"
          | "no-default-patterns"
          | "no-initial-select"
          | "no-hint-bold" => {
            if value == "1" || value == "true" {
              raw_args.push(format!("--{}", name));
            }
          }
          "hint-bold" => {
            if value == "0" || value == "false" {
              raw_args.push("--no-hint-bold".to_string());
            }
          }
          "underline" => {
            if !cli_style_override && self.overrides.underline.is_none() {
              raw_args.push("--underline".to_string());
              raw_args.push(value);
            }
          }
          "style" => {
            if !cli_style_override {
              raw_args.push("--style".to_string());
              raw_args.push(value);
            }
          }
          "alphabet" => {
            if self.overrides.alphabet.is_none() {
              raw_args.push("--alphabet".to_string());
              raw_args.push(value);
            }
          }
          "position" => {
            if !cli_style_override && self.overrides.position.is_none() {
              raw_args.push("--position".to_string());
              raw_args.push(value);
            }
          }
          "fg-color" | "bg-color" | "alt-bg-color" | "dim-color" | "hint-bg-color" | "hint-fg-color"
          | "underline-color" => {
            if !cli_style_override {
              let overridden = match name.as_str() {
                "fg-color" => self.overrides.fg_color.is_some(),
                "bg-color" => self.overrides.bg_color.is_some(),
                "hint-fg-color" => self.overrides.hint_fg_color.is_some(),
                "hint-bg-color" => self.overrides.hint_bg_color.is_some(),
                "underline-color" => self.overrides.underline_color.is_some(),
                _ => false,
              };
              if !overridden {
                raw_args.push(format!("--{}", name));
                raw_args.push(value);
              }
            }
          }
          "select-fg-color" | "select-bg-color" | "multi-fg-color" | "multi-bg-color" | "tab-width" => {
            raw_args.push(format!("--{}", name));
            raw_args.push(value);
          }
          _ if name.starts_with("regexp") => {
            if !cli_exclusive_regexps {
              raw_args.push("--regexp".to_string());
              raw_args.push(value.replace("\\\\", "\\"));
            }
          }
          _ => {}
        }
      }
    }

    // Apply direct CLI overrides (enables foot-like per-keybinding regex-launch!)
    if let Some(ref style) = self.overrides.style {
      raw_args.push("--style".to_string());
      raw_args.push(style.clone());
    }
    if let Some(ref alphabet) = self.overrides.alphabet {
      raw_args.push("--alphabet".to_string());
      raw_args.push(alphabet.clone());
    }
    if let Some(ref position) = self.overrides.position {
      raw_args.push("--position".to_string());
      raw_args.push(position.clone());
    }
    if let Some(ref fg) = self.overrides.fg_color {
      raw_args.push("--fg-color".to_string());
      raw_args.push(fg.clone());
    }
    if let Some(ref bg) = self.overrides.bg_color {
      raw_args.push("--bg-color".to_string());
      raw_args.push(bg.clone());
    }
    if let Some(ref hfg) = self.overrides.hint_fg_color {
      raw_args.push("--hint-fg-color".to_string());
      raw_args.push(hfg.clone());
    }
    if let Some(ref hbg) = self.overrides.hint_bg_color {
      raw_args.push("--hint-bg-color".to_string());
      raw_args.push(hbg.clone());
    }
    if let Some(ref ul) = self.overrides.underline {
      raw_args.push("--underline".to_string());
      raw_args.push(ul.clone());
    }
    if let Some(ref ulc) = self.overrides.underline_color {
      raw_args.push("--underline-color".to_string());
      raw_args.push(ulc.clone());
    }
    if self.overrides.no_default_patterns {
      raw_args.push("--no-default-patterns".to_string());
    }
    if self.overrides.no_initial_select {
      raw_args.push("--no-initial-select".to_string());
    }
    if self.overrides.no_hint_bold {
      raw_args.push("--no-hint-bold".to_string());
    }
    for re in &self.overrides.regexps {
      raw_args.push("--regexp".to_string());
      raw_args.push(re.clone());
    }

    if !raw_args.iter().any(|arg| arg == "--tab-width") {
      if let Some(ref tabs) = self.active_pane_tabs {
        if !tabs.is_empty() {
          raw_args.push("--tab-positions".to_string());
          raw_args.push(tabs.clone());
        }
      }
    }

    let active_pane_id = self.active_pane_id.as_ref().unwrap().clone();
    let height = self.active_pane_height.unwrap_or(i32::MAX);

    // Capture pane content synchronously
    let mut capture_args = vec![
      "capture-pane".to_string(),
      "-t".to_string(),
      active_pane_id,
      "-p".to_string(),
      "-e".to_string(),
    ];

    if let (Some(pane_height), Some(scroll_position)) = (self.active_pane_height, self.active_pane_scroll_position) {
      capture_args.push("-S".to_string());
      capture_args.push(format!("{}", -scroll_position));
      capture_args.push("-E".to_string());
      capture_args.push(format!("{}", pane_height - scroll_position - 1));
    }

    let params: Vec<String> = [vec!["tmux".to_string()], capture_args].concat();
    let captured_text = self.executor.execute(params);

    // Trim trailing default-bg spaces and empty lines, and tail to height in Rust
    let mut captured_lines: Vec<String> = captured_text.split('\n').map(|line| trim_captured_line(line)).collect();

    while let Some(last_line) = captured_lines.last() {
      if last_line.is_empty() {
        captured_lines.pop();
      } else {
        break;
      }
    }

    let tail_len = std::cmp::min(height as usize, captured_lines.len());
    let visible_lines = if captured_lines.is_empty() {
      &[]
    } else {
      &captured_lines[captured_lines.len() - tail_len..]
    };
    let final_text = visible_lines.join("\n");

    let _ = std::fs::remove_file(&self.ready_path);
    let _ = std::fs::remove_file(&self.tmp_last_path);
    std::fs::write(&self.captured_log_path, final_text).unwrap();

    self.prepared_args = Some(raw_args.clone());
    raw_args
  }

  /// Fast path (tmux 3.2+): render thumbs inside a pixel-exact borderless `display-popup -E -B`
  /// with direct `execvp` (no `/bin/sh`, no `new-window`, no `swap-pane`, no `resize-pane -Z`, no `wait-for`).
  /// Returns `false` if popup mode is disabled or unsupported so the caller falls back to `swap-pane`.
  pub fn run_popup(&mut self) -> bool {
    let raw_args = self.prepare_thumbs_invocation();
    if !self.use_popup {
      return false;
    }

    let active_pane_id = self.active_pane_id.as_ref().unwrap().clone();
    let expected_width = self.active_pane_width.unwrap().to_string();
    let expected_height = self.active_pane_height.unwrap().to_string();
    let thumbs_bin = format!("{}/target/release/thumbs", self.dir);

    let mut cmd = vec![
      "tmux".to_string(),
      "display-popup".to_string(),
      "-E".to_string(),
      "-B".to_string(),
      "-x".to_string(),
      "P".to_string(),
      "-y".to_string(),
      "P".to_string(),
      "-w".to_string(),
      expected_width,
      "-h".to_string(),
      expected_height,
      "-t".to_string(),
      active_pane_id,
      "--".to_string(),
      thumbs_bin,
      "--no-alt-screen".to_string(),
      "-f".to_string(),
      "%U:%H".to_string(),
      "-t".to_string(),
      self.tmp_last_path.clone(),
      "--input".to_string(),
      self.captured_log_path.clone(),
    ];
    cmd.extend(raw_args);

    let (ok, _, stderr) = self.executor.execute_with_stderr(cmd);
    // `display-popup -E` propagates `thumbs`'s exit code (1 when cancelled via Esc/Ctrl-c),
    // with empty stderr. Only fall back to swap-pane when tmux itself failed to open the popup.
    ok || stderr.is_empty()
  }

  pub fn execute_thumbs(&mut self) {
    let raw_args = self.prepare_thumbs_invocation();
    let mut args = Vec::with_capacity(raw_args.len());
    let mut iter = raw_args.iter();
    while let Some(arg) = iter.next() {
      args.push(arg.clone());
      let takes_value = matches!(
        arg.as_str(),
        "--underline"
          | "--style"
          | "--alphabet"
          | "--position"
          | "--fg-color"
          | "--bg-color"
          | "--alt-bg-color"
          | "--dim-color"
          | "--hint-bg-color"
          | "--hint-fg-color"
          | "--underline-color"
          | "--select-fg-color"
          | "--select-bg-color"
          | "--multi-fg-color"
          | "--multi-bg-color"
          | "--tab-width"
          | "--tab-positions"
          | "--regexp"
      );
      if takes_value {
        if let Some(val) = iter.next() {
          args.push(shell_quote(val));
        }
      }
    }

    let active_pane_id = self.active_pane_id.as_mut().unwrap().clone();
    let stderr_log_path = user_tmp_path("thumbs-stderr", ".log");

    // Fallback swap-pane path: spawn thumbs immediately (no shell wait_loop!) so thumbs
    // parses & matches in parallel with swap_panes(), then waits in-process on ready_path.
    let active_pane_zoomed = self.active_pane_zoomed.as_mut().unwrap().clone();
    let post_commands = if active_pane_zoomed {
      format!("\\; resize-pane -t {} -Z", active_pane_id)
    } else {
      "".to_string()
    };

    let expected_height = self.active_pane_height.unwrap();
    let expected_width = self.active_pane_width.unwrap();

    let pane_command = format!(
        "{dir}/target/release/thumbs -f '%U:%H' -t {tmp} --input {captured} --ready-file {ready} --expected-size {expected_w}x{expected_h} {args} 2>{stderr}; exec tmux swap-pane -t {active_pane_id} {post_commands} \\; wait-for -S {signal}",
        active_pane_id = active_pane_id,
        post_commands = post_commands,
        dir = self.dir,
        tmp = self.tmp_last_path,
        captured = self.captured_log_path,
        ready = self.ready_path,
        expected_w = expected_width,
        expected_h = expected_height,
        stderr = stderr_log_path,
        args = args.join(" "),
        signal = self.signal
    );

    let thumbs_command = vec![
      "tmux",
      "new-window",
      "-P",
      "-F",
      "#{pane_id}",
      "-d",
      "-n",
      "[thumbs]",
      pane_command.as_str(),
    ];

    let params: Vec<String> = thumbs_command.iter().map(|arg| arg.to_string()).collect();

    let thumbs_pane = self.executor.execute(params);
    let thumbs_pane_id = thumbs_pane.trim().to_string();

    self.thumbs_pane_id = Some(thumbs_pane_id);
  }

  pub fn swap_panes(&mut self) {
    let active_pane_id = self.active_pane_id.as_mut().unwrap().clone();
    let thumbs_pane_id = self.thumbs_pane_id.as_mut().unwrap().clone();
    let active_pane_zoomed = self.active_pane_zoomed.as_mut().unwrap().clone();

    // Combine @thumbs-active mark + swap-pane (+ zoom restore) into ONE atomic tmux invocation
    let mut swap_command = vec![
      "tmux".to_string(),
      "set-option".to_string(),
      "-p".to_string(),
      "-t".to_string(),
      thumbs_pane_id.clone(),
      "@thumbs-active".to_string(),
      "1".to_string(),
      ";".to_string(),
      "swap-pane".to_string(),
      "-d".to_string(),
      "-s".to_string(),
      active_pane_id,
      "-t".to_string(),
      thumbs_pane_id.clone(),
    ];

    if active_pane_zoomed {
      swap_command.push(";".to_string());
      swap_command.push("resize-pane".to_string());
      swap_command.push("-t".to_string());
      swap_command.push(thumbs_pane_id);
      swap_command.push("-Z".to_string());
    }

    let params = swap_command
      .iter()
      .filter(|&s| !s.is_empty())
      .map(|arg| arg.to_string())
      .collect();

    self.executor.execute(params);

    // Signal thumbs that the pane has been swapped & resized
    let _ = std::fs::write(&self.ready_path, b"1");
  }

  pub fn wait_thumbs(&mut self) {
    let wait_command = vec!["tmux", "wait-for", self.signal.as_str()];
    let params = wait_command.iter().map(|arg| arg.to_string()).collect();

    self.executor.execute(params);
  }

  pub fn retrieve_content(&mut self) {
    let content = std::fs::read_to_string(&self.tmp_last_path)
      .unwrap_or_default()
      .trim_end()
      .to_string();
    self.content = Some(content);
  }

  pub fn destroy_content(&mut self) {
    let _ = std::fs::remove_file(&self.tmp_last_path);
    let _ = std::fs::remove_file(&self.captured_log_path);
    let _ = std::fs::remove_file(&self.ready_path);
  }

  pub fn send_osc52(&mut self) {}

  pub fn execute_command(&mut self) {
    let content = self.content.clone().unwrap();
    if content.is_empty() {
      return;
    }
    let items: Vec<&str> = content.split('\n').collect();

    if items.len() > 1 {
      let text = items
        .iter()
        .map(|item| item.splitn(2, ':').last().unwrap())
        .collect::<Vec<&str>>()
        .join(" ");

      self.execute_final_command(&text, &self.multi_command.clone());

      return;
    }

    // Only one item
    let item: &str = items.first().unwrap();

    let mut splitter = item.splitn(2, ':');

    if let Some(upcase) = splitter.next() {
      if let Some(text) = splitter.next() {
        if self.osc52 {
          use base64::Engine;
          let base64_text = base64::prelude::BASE64_STANDARD.encode(text.as_bytes());
          let osc_seq = format!("\x1b]52;0;{}\x07", base64_text);
          let tmux_seq = format!("\x1bPtmux;{}\x1b\\", osc_seq.replace("\x1b", "\x1b\x1b"));

          std::thread::sleep(std::time::Duration::from_millis(100));

          std::io::stdout().write_all(tmux_seq.as_bytes()).unwrap();
          std::io::stdout().flush().unwrap();
        }

        let execute_command = if upcase.trim_end() == "true" {
          self.upcase_command.clone()
        } else {
          self.command.clone()
        };

        self.execute_final_command(text.trim_end(), &execute_command);
      }
    }
  }

  pub fn execute_final_command(&mut self, text: &str, execute_command: &str) {
    let mut final_command = str::replace(execute_command, "{}", "${THUMB}");
    if let Some(ref active_pane) = self.active_pane_id {
      final_command = str::replace(&final_command, "{active_pane}", active_pane);
    }
    let retrieve_command = vec![
      "bash",
      "-c",
      "export THUMB=\"$1\"; eval \"$2\"",
      "--",
      text,
      final_command.as_str(),
    ];

    let params = retrieve_command.iter().map(|arg| arg.to_string()).collect();

    self.executor.execute(params);
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  struct TestShell {
    outputs: Vec<String>,
    executed: Option<Vec<String>>,
  }

  impl TestShell {
    fn new(outputs: Vec<String>) -> TestShell {
      TestShell {
        executed: None,
        outputs,
      }
    }
  }

  impl Executor for TestShell {
    fn execute(&mut self, args: Vec<String>) -> String {
      self.executed = Some(args);
      self.outputs.pop().unwrap()
    }

    fn last_executed(&self) -> Option<Vec<String>> {
      self.executed.clone()
    }
  }

  #[test]
  fn prevent_nested_execution_in_thumbs_pane() {
    let last_command_outputs = vec!["%97:0:24::0:1:thumbs:@0:80".to_string()];
    let mut executor = TestShell::new(last_command_outputs);
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );

    assert_eq!(swapper.capture_active_pane(), false);
    assert_eq!(swapper.active_pane_id, None);
  }

  #[test]
  fn retrieve_active_pane() {
    let last_command_outputs = vec!["%97:0:24::0::active:@0:120".to_string()];
    let mut executor = TestShell::new(last_command_outputs);
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );

    swapper.capture_active_pane();

    assert_eq!(swapper.active_pane_id.unwrap(), "%97");
    assert_eq!(swapper.active_pane_height.unwrap(), 24);
    assert_eq!(swapper.active_pane_width.unwrap(), 120);
    assert_eq!(swapper.active_pane_tabs, None);
  }

  #[test]
  fn retrieve_active_pane_with_tabs() {
    let last_command_outputs = vec!["%97:0:24::0::active:@0:120:0,2,4,6,8".to_string()];
    let mut executor = TestShell::new(last_command_outputs);
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );

    swapper.capture_active_pane();

    assert_eq!(swapper.active_pane_id.unwrap(), "%97");
    assert_eq!(swapper.active_pane_height.unwrap(), 24);
    assert_eq!(swapper.active_pane_width.unwrap(), 120);
    assert_eq!(swapper.active_pane_tabs.unwrap(), "0,2,4,6,8");
  }

  #[test]
  fn swap_panes() {
    let last_command_outputs = vec![
      "".to_string(),
      "%100".to_string(),
      "/tmp/some_path\n".to_string(),
      "".to_string(),
      "%98:0:24::0::active:@0:80".to_string(),
    ];
    let mut executor = TestShell::new(last_command_outputs);
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );

    swapper.capture_active_pane();
    swapper.execute_thumbs();
    swapper.swap_panes();
    swapper.destroy_content();

    let expectation = vec![
      "tmux",
      "set-option",
      "-p",
      "-t",
      "%100",
      "@thumbs-active",
      "1",
      ";",
      "swap-pane",
      "-d",
      "-s",
      "%98",
      "-t",
      "%100",
    ];

    assert_eq!(executor.last_executed().unwrap(), expectation);
  }

  #[test]
  fn run_popup_command() {
    let last_command_outputs = vec![
      "".to_string(),
      "/tmp/some_path\n".to_string(),
      "@thumbs-style foot".to_string(),
      "%98:0:24::0::active:@0:120".to_string(),
    ];
    let mut executor = TestShell::new(last_command_outputs);
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "/opt/thumbs".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );

    swapper.capture_active_pane();
    assert!(swapper.run_popup());
    swapper.destroy_content();

    let cmd = executor.last_executed().unwrap();
    assert_eq!(
      &cmd[..17],
      &[
        "tmux",
        "display-popup",
        "-E",
        "-B",
        "-x",
        "P",
        "-y",
        "P",
        "-w",
        "120",
        "-h",
        "24",
        "-t",
        "%98",
        "--",
        "/opt/thumbs/target/release/thumbs",
        "--no-alt-screen",
      ]
    );
    assert!(cmd.contains(&"--style".to_string()));
    assert!(cmd.contains(&"foot".to_string()));
  }

  struct FailingPopupShell {
    outputs: Vec<String>,
    popup_ok: bool,
    popup_stderr: String,
    executed: Option<Vec<String>>,
  }

  impl Executor for FailingPopupShell {
    fn execute(&mut self, args: Vec<String>) -> String {
      self.executed = Some(args);
      self.outputs.pop().unwrap()
    }

    fn execute_with_stderr(&mut self, args: Vec<String>) -> (bool, String, String) {
      let is_popup = args.get(1).map(|s| s.as_str()) == Some("display-popup");
      let out = self.execute(args);
      if is_popup {
        (self.popup_ok, out, self.popup_stderr.clone())
      } else {
        (true, out, String::new())
      }
    }

    fn last_executed(&self) -> Option<Vec<String>> {
      self.executed.clone()
    }
  }

  #[test]
  fn popup_cancel_does_not_fallback_to_swap_pane() {
    // When user presses Esc inside popup, thumbs exits 1 -> display-popup exits 1 with empty stderr.
    let mut executor = FailingPopupShell {
      outputs: vec![
        "".to_string(),
        "/tmp/some_path\n".to_string(),
        "".to_string(),
        "%98:0:24::0::active:@0:120".to_string(),
      ],
      popup_ok: false,
      popup_stderr: String::new(),
      executed: None,
    };
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "/opt/thumbs".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );
    swapper.capture_active_pane();
    assert!(
      swapper.run_popup(),
      "Cancel exit(1) with empty stderr must NOT trigger swap-pane fallback"
    );
    swapper.destroy_content();

    // When tmux itself rejects display-popup (e.g. old tmux without -B), stderr is non-empty -> fallback!
    let mut executor_err = FailingPopupShell {
      outputs: vec![
        "".to_string(),
        "/tmp/some_path\n".to_string(),
        "".to_string(),
        "%98:0:24::0::active:@0:120".to_string(),
      ],
      popup_ok: false,
      popup_stderr: "unknown flag -B".to_string(),
      executed: None,
    };
    let mut swapper_err = Swapper::new(
      Box::new(&mut executor_err),
      "/opt/thumbs".to_string(),
      "".to_string(),
      "".to_string(),
      "".to_string(),
      false,
    );
    swapper_err.capture_active_pane();
    assert!(
      !swapper_err.run_popup(),
      "Popup launch error must fall back to swap-pane"
    );
    swapper_err.destroy_content();
  }

  #[test]
  fn test_shell_quote() {
    assert_eq!(shell_quote("simple"), "'simple'");
    assert_eq!(shell_quote("a'b'c"), "'a'\\''b'\\''c'");
  }

  #[test]
  fn quoted_execution() {
    let last_command_outputs = vec!["Blah blah blah, the ignored user script output".to_string()];
    let mut executor = TestShell::new(last_command_outputs);

    let user_command = "echo \"{active_pane} {}\"".to_string();
    let upcase_command = "open \"{}\"".to_string();
    let multi_command = "open \"{}\"".to_string();
    let mut swapper = Swapper::new(
      Box::new(&mut executor),
      "".to_string(),
      user_command,
      upcase_command,
      multi_command,
      false,
    );

    swapper.active_pane_id = Some("%99".to_string());
    swapper.content = Some(format!(
      "{do_upcase}:{thumb_text}",
      do_upcase = false,
      thumb_text = "foobar;rm *",
    ));
    swapper.execute_command();

    let expectation = vec![
      "bash",
      "-c",
      "export THUMB=\"$1\"; eval \"$2\"",
      "--",
      "foobar;rm *",
      "echo \"%99 ${THUMB}\"",
    ];

    assert_eq!(executor.last_executed().unwrap(), expectation);
  }

  #[test]
  fn test_parse_option_line() {
    assert_eq!(
      parse_option_line(r#"@thumbs-command "tmux set-buffer -w {}""#),
      Some(("command".to_string(), "tmux set-buffer -w {}".to_string()))
    );
    assert_eq!(
      parse_option_line(r#"@thumbs-upcase-command "\~/.dotfiles/tmux/run-tmux-fingers \"{}\"""#),
      Some((
        "upcase-command".to_string(),
        r#"~/.dotfiles/tmux/run-tmux-fingers "{}""#.to_string()
      ))
    );
    assert_eq!(
      parse_option_line(r#"@thumbs-unique 1"#),
      Some(("unique".to_string(), "1".to_string()))
    );
    assert_eq!(
      parse_option_line(r#"@thumbs-regexp-1 "[0-9]+""#),
      Some(("regexp-1".to_string(), "[0-9]+".to_string()))
    );
    assert_eq!(parse_option_line(r#"not-a-thumbs-option value"#), None);
  }

  #[test]
  fn test_trim_captured_line() {
    // Whitespace-only with foreground SGRs trims to empty string
    assert_eq!(trim_captured_line("  \x1b[38;2;192;202;245m  \x1b[39m"), "");
    assert_eq!(trim_captured_line("\x1b[39m"), "");
    assert_eq!(trim_captured_line("\x1b[1m\x1b[38;2;122;162;247m  \x1b[0m"), "");

    // Trailing default-bg spaces before final SGR reset are stripped while keeping reset
    assert_eq!(
      trim_captured_line("  \x1b[38;2;192;202;245mhello.\x1b[39m                    \x1b[38;2;192;202;245m   \x1b[39m"),
      "  \x1b[38;2;192;202;245mhello.\x1b[39m"
    );

    // Trailing spaces with active background color (e.g. statusline) are preserved
    assert_eq!(
      trim_captured_line("\x1b[48;2;30;30;46m NORMAL     \x1b[0m"),
      "\x1b[48;2;30;30;46m NORMAL     \x1b[0m"
    );
  }
}

fn app_args() -> clap::ArgMatches {
  Command::new("tmux-thumbs")
    .version(env!("CARGO_PKG_VERSION"))
    .about("A lightning fast version of tmux-fingers, copy/pasting tmux like vimium/vimperator")
    .arg(
      Arg::new("dir")
        .help("Directory where to execute thumbs")
        .long("dir")
        .num_args(1)
        .default_value(""),
    )
    .arg(
      Arg::new("command")
        .help("Command to execute after choose a hint")
        .long("command")
        .num_args(1)
        .default_value("tmux set-buffer -- \"{}\" && tmux display-message \"Copied {}\""),
    )
    .arg(
      Arg::new("upcase_command")
        .help("Command to execute after choose a hint, in upcase")
        .long("upcase-command")
        .num_args(1)
        .default_value("tmux set-buffer -- \"{}\" && tmux paste-buffer && tmux display-message \"Copied {}\""),
    )
    .arg(
      Arg::new("multi_command")
        .help("Command to execute after choose multiple hints")
        .long("multi-command")
        .num_args(1)
        .default_value("tmux set-buffer -- \"{}\" && tmux paste-buffer && tmux display-message \"Multi copied {}\""),
    )
    .arg(
      Arg::new("osc52")
        .help("Print OSC52 copy escape sequence in addition to running the pick command")
        .long("osc52")
        .short('o')
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("style")
        .help("UI style preset override (default, foot)")
        .long("style")
        .num_args(1),
    )
    .arg(
      Arg::new("alphabet")
        .help("Alphabet override")
        .long("alphabet")
        .short('a')
        .num_args(1),
    )
    .arg(
      Arg::new("position")
        .help("Hint position override")
        .long("position")
        .short('p')
        .num_args(1),
    )
    .arg(
      Arg::new("fg_color")
        .help("Match foreground color override (or 'preserve')")
        .long("fg-color")
        .num_args(1),
    )
    .arg(
      Arg::new("bg_color")
        .help("Match background color override")
        .long("bg-color")
        .num_args(1),
    )
    .arg(
      Arg::new("hint_fg_color")
        .help("Hint foreground color override")
        .long("hint-fg-color")
        .num_args(1),
    )
    .arg(
      Arg::new("hint_bg_color")
        .help("Hint background color override")
        .long("hint-bg-color")
        .num_args(1),
    )
    .arg(
      Arg::new("underline")
        .help("Underline matched text (single, double, curly, dotted, dashed)")
        .long("underline")
        .num_args(0..=1)
        .default_missing_value("single"),
    )
    .arg(
      Arg::new("underline_color")
        .help("Underline color override (SGR 58)")
        .long("underline-color")
        .num_args(1),
    )
    .arg(
      Arg::new("no_default_patterns")
        .help("Disable built-in patterns and match only custom --regexp patterns")
        .long("no-default-patterns")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("no_initial_select")
        .help("Only highlight selection after pressing arrow/Tab keys")
        .long("no-initial-select")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("no_hint_bold")
        .help("Disable bold styling on hint jump labels")
        .long("no-hint-bold")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("no_popup")
        .help("Use legacy swap-pane mode instead of borderless display-popup overlay")
        .long("no-popup")
        .action(ArgAction::SetTrue),
    )
    .arg(
      Arg::new("regexp")
        .help("Extra regexp pattern(s) to match")
        .long("regexp")
        .short('x')
        .num_args(1..)
        .action(ArgAction::Append),
    )
    .get_matches()
}

fn main() -> std::io::Result<()> {
  let args = app_args();
  let dir = args.get_one::<String>("dir").unwrap();
  let command = args.get_one::<String>("command").unwrap();
  let upcase_command = args.get_one::<String>("upcase_command").unwrap();
  let multi_command = args.get_one::<String>("multi_command").unwrap();
  let osc52 = args.get_flag("osc52");

  if dir.is_empty() {
    panic!("Invalid tmux-thumbs execution. Are you trying to execute tmux-thumbs directly?")
  }

  let overrides = CliOverrides {
    command_set: args.value_source("command") == Some(ValueSource::CommandLine),
    upcase_command_set: args.value_source("upcase_command") == Some(ValueSource::CommandLine),
    multi_command_set: args.value_source("multi_command") == Some(ValueSource::CommandLine),
    style: args.get_one::<String>("style").cloned(),
    alphabet: args.get_one::<String>("alphabet").cloned(),
    position: args.get_one::<String>("position").cloned(),
    fg_color: args.get_one::<String>("fg_color").cloned(),
    bg_color: args.get_one::<String>("bg_color").cloned(),
    hint_fg_color: args.get_one::<String>("hint_fg_color").cloned(),
    hint_bg_color: args.get_one::<String>("hint_bg_color").cloned(),
    underline: args.get_one::<String>("underline").cloned(),
    underline_color: args.get_one::<String>("underline_color").cloned(),
    no_default_patterns: args.get_flag("no_default_patterns"),
    no_initial_select: args.get_flag("no_initial_select"),
    no_hint_bold: args.get_flag("no_hint_bold"),
    no_popup: args.get_flag("no_popup"),
    regexps: args
      .get_many::<String>("regexp")
      .map(|items| items.cloned().collect())
      .unwrap_or_default(),
  };

  let mut executor = RealShell::new();
  let mut swapper = Swapper::new_with_overrides(
    Box::new(&mut executor),
    dir.to_string(),
    command.to_string(),
    upcase_command.to_string(),
    multi_command.to_string(),
    osc52,
    overrides,
  );

  if !swapper.capture_active_pane() {
    return Ok(());
  }
  if !swapper.run_popup() {
    swapper.execute_thumbs();
    swapper.swap_panes();
    swapper.wait_thumbs();
  }
  swapper.retrieve_content();
  swapper.destroy_content();
  swapper.execute_command();

  Ok(())
}
