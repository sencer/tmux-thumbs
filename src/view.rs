use super::*;
use std::io::{stdout, Read, Write};
use termion::event::Key;
use termion::input::TermRead;
use termion::raw::IntoRawMode;
use termion::screen::IntoAlternateScreen;
use termion::{color, cursor};

use unicode_width::UnicodeWidthStr;

const SYNC_START: &str = "\x1b[?2026h";
const SYNC_END: &str = "\x1b[?2026l";

#[derive(Clone, Debug)]
pub struct ViewOptions {
  pub preserve_match_fg: bool,
  pub bg_is_default: bool,
  pub underline_seq: Option<&'static str>,
  pub underline_color_seq: Option<String>,
  pub hint_bold: bool,
  pub select_on_nav: bool,
  pub no_default_patterns: bool,
  pub no_alt_screen: bool,
}

impl Default for ViewOptions {
  fn default() -> Self {
    Self {
      preserve_match_fg: false,
      bg_is_default: false,
      underline_seq: None,
      underline_color_seq: None,
      hint_bold: true,
      select_on_nav: false,
      no_default_patterns: false,
      no_alt_screen: false,
    }
  }
}

pub fn parse_underline_style(style: &str) -> Option<&'static str> {
  match style {
    "0" | "false" | "none" | "off" => None,
    "1" | "true" | "single" | "solid" | "underline" => Some("\x1b[4m"),
    "double" => Some("\x1b[4:2m"),
    "curly" | "undercurl" => Some("\x1b[4:3m"),
    "dotted" => Some("\x1b[4:4m"),
    "dashed" => Some("\x1b[4:5m"),
    _ => Some("\x1b[4m"),
  }
}

pub struct View<'a> {
  state: &'a state::State<'a>,
  skip: usize,
  navigated: bool,
  multi: bool,
  contrast: bool,
  faint: bool,
  position: &'a str,
  matches: Vec<state::Match<'a>>,
  select_foreground_color: Box<dyn color::Color>,
  select_background_color: Box<dyn color::Color>,
  multi_foreground_color: Box<dyn color::Color>,
  multi_background_color: Box<dyn color::Color>,
  foreground_color: Box<dyn color::Color>,
  background_color: Box<dyn color::Color>,
  alt_background_color: Option<Box<dyn color::Color>>,
  dim_color: Option<Box<dyn color::Color>>,
  hint_background_color: Box<dyn color::Color>,
  hint_foreground_color: Box<dyn color::Color>,
  options: ViewOptions,
  chosen: Vec<(String, bool)>,
  bg_size: Option<(usize, usize)>,
  bg_rows: Vec<Vec<u8>>,
  rendered_size: Option<(usize, usize)>,
  row_overlays: Vec<Vec<u8>>,
  prev_row_overlays: Vec<Vec<u8>>,
  frame_buf: Vec<u8>,
}

enum CaptureEvent {
  Exit,
  Hint,
}

impl<'a> View<'a> {
  #[allow(dead_code, clippy::too_many_arguments)]
  pub fn new(
    state: &'a state::State<'a>,
    multi: bool,
    reverse: bool,
    unique: bool,
    contrast: bool,
    faint: bool,
    position: &'a str,
    select_foreground_color: Box<dyn color::Color>,
    select_background_color: Box<dyn color::Color>,
    multi_foreground_color: Box<dyn color::Color>,
    multi_background_color: Box<dyn color::Color>,
    foreground_color: Box<dyn color::Color>,
    background_color: Box<dyn color::Color>,
    alt_background_color: Option<Box<dyn color::Color>>,
    dim_color: Option<Box<dyn color::Color>>,
    hint_foreground_color: Box<dyn color::Color>,
    hint_background_color: Box<dyn color::Color>,
  ) -> View<'a> {
    Self::new_with_options(
      state,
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
      ViewOptions::default(),
    )
  }

  #[allow(clippy::too_many_arguments)]
  pub fn new_with_options(
    state: &'a state::State<'a>,
    multi: bool,
    reverse: bool,
    unique: bool,
    contrast: bool,
    faint: bool,
    position: &'a str,
    select_foreground_color: Box<dyn color::Color>,
    select_background_color: Box<dyn color::Color>,
    multi_foreground_color: Box<dyn color::Color>,
    multi_background_color: Box<dyn color::Color>,
    foreground_color: Box<dyn color::Color>,
    background_color: Box<dyn color::Color>,
    alt_background_color: Option<Box<dyn color::Color>>,
    dim_color: Option<Box<dyn color::Color>>,
    hint_foreground_color: Box<dyn color::Color>,
    hint_background_color: Box<dyn color::Color>,
    options: ViewOptions,
  ) -> View<'a> {
    let matches = state.matches_with_options(reverse, unique, options.no_default_patterns);
    let skip = if reverse { matches.len().saturating_sub(1) } else { 0 };

    View {
      state,
      skip,
      navigated: false,
      multi,
      contrast,
      faint,
      position,
      matches,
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
      options,
      chosen: vec![],
      bg_size: None,
      bg_rows: Vec::new(),
      rendered_size: None,
      row_overlays: Vec::new(),
      prev_row_overlays: Vec::new(),
      frame_buf: Vec::with_capacity(16384),
    }
  }

  pub fn prev(&mut self) {
    self.navigated = true;
    if self.skip > 0 {
      self.skip -= 1;
    }
  }

  pub fn next(&mut self) {
    self.navigated = true;
    if self.skip < self.matches.len().saturating_sub(1) {
      self.skip += 1;
    }
  }

  fn make_hint_text(&self, hint: &str) -> String {
    if self.contrast {
      format!("[{}]", hint)
    } else {
      hint.to_string()
    }
  }

  fn toggle_or_choose(&mut self, text: &str, upcase: bool) {
    if self.multi {
      if let Some(pos) = self.chosen.iter().position(|(t, _)| t == text) {
        self.chosen.remove(pos);
      } else {
        self.chosen.push((text.to_string(), upcase));
      }
    } else {
      self.chosen.push((text.to_string(), upcase));
    }
  }

  fn build_bg_rows(&mut self, w: usize, h: usize) {
    if self.bg_size == Some((w, h)) {
      return;
    }

    let (dim_fg, reset_fg) = if let Some(ref dim) = self.dim_color {
      (format!("{}", color::Fg(&**dim)), format!("{}", color::Fg(color::Reset)))
    } else {
      (String::new(), String::new())
    };

    self.bg_rows.clear();
    self.bg_rows.resize_with(h, Vec::new);

    for (index, line) in self.state.lines.iter().enumerate() {
      if index >= h {
        break;
      }
      let clean = line.trim_end_matches(|c: char| c.is_whitespace());
      if !clean.is_empty() || self.alt_background_color.is_some() {
        let goto = cursor::Goto(1, index as u16 + 1);
        let line_vis_width = self.state.line_widths[index];
        let trimmed_cow: std::borrow::Cow<'_, str> = if line_vis_width > w {
          std::borrow::Cow::Owned(slice_line_to_width(line, w, &self.state.tab_stops))
        } else {
          std::borrow::Cow::Borrowed(line)
        };

        let bg_color = if self.alt_background_color.is_some() {
          let bg = if index % 2 == 0 {
            &self.background_color
          } else {
            self.alt_background_color.as_ref().unwrap()
          };
          Some(&**bg)
        } else {
          None
        };

        let final_line = style_ansi_line(&trimmed_cow, self.faint, bg_color, &self.state.tab_stops);
        let row_buf = &mut self.bg_rows[index];
        row_buf.reserve(final_line.len() + 24);
        write!(row_buf, "{goto}{dim_fg}{final_line}{reset_fg}").unwrap();
      }
    }

    self.bg_size = Some((w, h));
    self.rendered_size = None;
    self.row_overlays.clear();
    self.row_overlays.resize_with(h, Vec::new);
    self.prev_row_overlays.clear();
    self.prev_row_overlays.resize_with(h, Vec::new);
  }

  fn render(&mut self, stdout: &mut dyn Write, typed_hint: &str) {
    let (width, height) = termion::terminal_size().unwrap_or((80, 24));
    let w = if width == 0 { 80 } else { width as usize };
    let h = if height == 0 { 24 } else { height as usize };

    self.build_bg_rows(w, h);

    for ov in &mut self.row_overlays {
      ov.clear();
    }

    let show_selection = !self.options.select_on_nav || self.navigated;
    let selected = if show_selection {
      self.matches.get(self.skip)
    } else {
      None
    };
    let filtering = !typed_hint.is_empty();
    let underline_seq = self.options.underline_seq.unwrap_or("");
    let underline_color_seq = self.options.underline_color_seq.as_deref().unwrap_or("");
    let underline_reset = if !underline_seq.is_empty() {
      if !underline_color_seq.is_empty() {
        "\x1b[24;59m"
      } else {
        "\x1b[24m"
      }
    } else {
      ""
    };

    // Pass 1: Build per-row match overlays (live-filtered by typed_hint like foot)
    for mat in self.matches.iter() {
      let chosen_hint = self.chosen.iter().any(|(hint, _)| hint == mat.text);
      let hint_matches_prefix = match mat.hint.as_deref() {
        Some(h) => !filtering || h.starts_with(typed_hint),
        None => !filtering,
      };
      if !hint_matches_prefix && !chosen_hint {
        continue;
      }

      let is_selected = selected == Some(mat);
      let screen_x = mat.visual_x;
      let screen_y = mat.y as usize;

      if screen_y >= h || screen_x >= w {
        continue;
      }

      let use_preserve_fg = self.options.preserve_match_fg && !chosen_hint && !is_selected;
      let preserve_bg = use_preserve_fg && self.alt_background_color.is_none() && self.options.bg_is_default;

      let selected_color = if chosen_hint {
        &self.multi_foreground_color
      } else if is_selected {
        &self.select_foreground_color
      } else {
        &self.foreground_color
      };
      let selected_background_color = if chosen_hint {
        &self.multi_background_color
      } else if is_selected {
        &self.select_background_color
      } else if let Some(ref alt_bg) = self.alt_background_color {
        if screen_y % 2 == 1 {
          alt_bg
        } else {
          &self.background_color
        }
      } else {
        &self.background_color
      };

      let max_row_width = w - screen_x;
      let raw_width = mat.text.width();

      if screen_x + raw_width <= w {
        let row_ov = &mut self.row_overlays[screen_y];
        if use_preserve_fg {
          let line = self.state.lines[screen_y];
          let preserved = extract_preserved_match_ansi(line, screen_x, raw_width, &self.state.tab_stops, preserve_bg);
          write!(
            row_ov,
            "{goto}{bg}{ul}{ulc}\x1b[22m{text}{ulr}\x1b[22;23m{resetf}{resetb}",
            goto = cursor::Goto(screen_x as u16 + 1, screen_y as u16 + 1),
            bg = color::Bg(&**selected_background_color),
            ul = underline_seq,
            ulc = underline_color_seq,
            text = preserved,
            ulr = underline_reset,
            resetf = color::Fg(color::Reset),
            resetb = color::Bg(color::Reset),
          )
          .unwrap();
        } else {
          let clamped_text = if raw_width > max_row_width {
            slice_line_to_width(mat.text, max_row_width, &self.state.tab_stops)
          } else {
            mat.text.to_string()
          };
          write!(
            row_ov,
            "{goto}{background}{foreground}{ul}{ulc}{text}{ulr}{resetf}{resetb}",
            goto = cursor::Goto(screen_x as u16 + 1, screen_y as u16 + 1),
            foreground = color::Fg(&**selected_color),
            background = color::Bg(&**selected_background_color),
            ul = underline_seq,
            ulc = underline_color_seq,
            ulr = underline_reset,
            resetf = color::Fg(color::Reset),
            resetb = color::Bg(color::Reset),
            text = &clamped_text
          )
          .unwrap();
        }
      } else {
        // Multi-row wrapped match: render row-by-row without scrolling past bottom row h
        let mut remaining = mat.text;
        let mut cur_x = screen_x;
        let mut cur_y = screen_y;
        let mut src_col = screen_x;
        while !remaining.is_empty() && cur_y < h {
          let avail = w.saturating_sub(cur_x);
          if avail == 0 {
            break;
          }
          let chunk = slice_line_to_width(remaining, avail, &self.state.tab_stops);
          if chunk.is_empty() {
            break;
          }
          let chunk_w = chunk.width();
          let row_ov = &mut self.row_overlays[cur_y];
          if use_preserve_fg {
            let preserved = extract_preserved_match_ansi(
              self.state.lines[screen_y],
              src_col,
              chunk_w,
              &self.state.tab_stops,
              preserve_bg,
            );
            write!(
              row_ov,
              "{goto}{bg}{ul}{ulc}\x1b[22m{text}{ulr}\x1b[22;23m{resetf}{resetb}",
              goto = cursor::Goto(cur_x as u16 + 1, cur_y as u16 + 1),
              bg = color::Bg(&**selected_background_color),
              ul = underline_seq,
              ulc = underline_color_seq,
              text = preserved,
              ulr = underline_reset,
              resetf = color::Fg(color::Reset),
              resetb = color::Bg(color::Reset),
            )
            .unwrap();
          } else {
            write!(
              row_ov,
              "{goto}{background}{foreground}{ul}{ulc}{text}{ulr}{resetf}{resetb}",
              goto = cursor::Goto(cur_x as u16 + 1, cur_y as u16 + 1),
              foreground = color::Fg(&**selected_color),
              background = color::Bg(&**selected_background_color),
              ul = underline_seq,
              ulc = underline_color_seq,
              ulr = underline_reset,
              resetf = color::Fg(color::Reset),
              resetb = color::Bg(color::Reset),
              text = &chunk
            )
            .unwrap();
          }
          remaining = &remaining[chunk.len()..];
          src_col += chunk_w;
          cur_x = 0;
          cur_y += 1;
        }
      }
    }

    // Pass 2: Append jump-label hints to per-row overlays (live-filtered by typed_hint)
    let mut last_hint_row: Option<usize> = None;
    let mut last_hint_end_x: usize = 0;
    let bold_on = if self.options.hint_bold { "\x1b[1m" } else { "" };
    let bold_off = if self.options.hint_bold { "\x1b[22m" } else { "" };

    for mat in self.matches.iter() {
      if let Some(ref hint) = mat.hint {
        if filtering && !hint.starts_with(typed_hint) {
          continue;
        }

        let visual_offset = mat.visual_x;
        let hint_screen_y = mat.y as usize;

        if hint_screen_y >= h || visual_offset >= w {
          continue;
        }

        let hint_text = self.make_hint_text(hint.as_str());
        let match_width = mat.text.width() as i16;
        let hint_width = hint_text.width() as i16;

        let extra_position: i16 = match self.position {
          "right" => match_width - hint_width,
          "off_left" => -hint_width,
          "off_right" => match_width,
          _ => 0,
        };

        let max_x = w.saturating_sub(hint_width as usize);
        let mut hint_screen_x = std::cmp::max(visual_offset as i16 + extra_position, 0) as usize;
        if hint_screen_x > max_x {
          hint_screen_x = max_x;
        }

        // Prevent off_left hint from colliding with the previous hint on the same row
        if self.position == "off_left" && last_hint_row == Some(hint_screen_y) && hint_screen_x < last_hint_end_x {
          hint_screen_x = std::cmp::min(visual_offset, max_x);
        }

        last_hint_row = Some(hint_screen_y);
        last_hint_end_x = hint_screen_x + hint_width as usize;

        let row_ov = &mut self.row_overlays[hint_screen_y];
        if filtering {
          let suffix = &hint[typed_hint.len()..];
          let prefix_open = if self.contrast { "[" } else { "" };
          let suffix_close = if self.contrast { "]" } else { "" };
          write!(
            row_ov,
            "{goto}{hint_bg}{hint_fg}{open}\x1b[2m{typed}\x1b[22m{bold_on}{rest}{close}{bold_off}{resetf}{resetb}",
            goto = cursor::Goto(hint_screen_x as u16 + 1, hint_screen_y as u16 + 1),
            hint_fg = color::Fg(&*self.hint_foreground_color),
            hint_bg = color::Bg(&*self.hint_background_color),
            open = prefix_open,
            typed = typed_hint,
            bold_on = bold_on,
            rest = suffix,
            close = suffix_close,
            bold_off = bold_off,
            resetf = color::Fg(color::Reset),
            resetb = color::Bg(color::Reset),
          )
          .unwrap();
        } else {
          write!(
            row_ov,
            "{goto}{background}{foreground}{bold_on}{text}{bold_off}{resetf}{resetb}",
            goto = cursor::Goto(hint_screen_x as u16 + 1, hint_screen_y as u16 + 1),
            foreground = color::Fg(&*self.hint_foreground_color),
            background = color::Bg(&*self.hint_background_color),
            bold_on = bold_on,
            bold_off = bold_off,
            resetf = color::Fg(color::Reset),
            resetb = color::Bg(color::Reset),
            text = &hint_text
          )
          .unwrap();
        }
      }
    }

    // Subtle multi-select badge in bottom-right corner ONLY when multi-select mode is active
    if self.multi && h > 0 {
      let badge = format!(" MULTI ({}) [Space: ok] ", self.chosen.len());
      let badge_w = badge.width();
      if w >= badge_w {
        let badge_x = w - badge_w;
        write!(
          self.row_overlays[h - 1],
          "{goto}{bg}{fg}\x1b[1m{badge}\x1b[22m{resetf}{resetb}",
          goto = cursor::Goto(badge_x as u16 + 1, h as u16),
          fg = color::Fg(&*self.hint_foreground_color),
          bg = color::Bg(&*self.hint_background_color),
          badge = badge,
          resetf = color::Fg(color::Reset),
          resetb = color::Bg(color::Reset),
        )
        .unwrap();
      }
    }

    // Emit full frame on first draw (or resize), and ONLY changed rows on subsequent keypresses!
    let full_redraw = self.rendered_size != Some((w, h));
    self.frame_buf.clear();
    let has_alt_bg = self.alt_background_color.is_some();
    let mut any_row_written = false;

    for r in 0..h {
      if !full_redraw && self.row_overlays[r] == self.prev_row_overlays[r] {
        continue;
      }

      if full_redraw && self.bg_rows[r].is_empty() && self.row_overlays[r].is_empty() {
        self.prev_row_overlays[r].clear();
        continue;
      }

      if !any_row_written {
        self.frame_buf.extend_from_slice(SYNC_START.as_bytes());
        if full_redraw {
          write!(self.frame_buf, "{}", cursor::Hide).unwrap();
        }
        any_row_written = true;
      }

      if self.bg_rows[r].is_empty() {
        write!(self.frame_buf, "{}\x1b[K", cursor::Goto(1, r as u16 + 1)).unwrap();
      } else {
        self.frame_buf.extend_from_slice(&self.bg_rows[r]);
        if !full_redraw && !has_alt_bg {
          self.frame_buf.extend_from_slice(b"\x1b[K");
        }
      }

      self.frame_buf.extend_from_slice(&self.row_overlays[r]);
      self.prev_row_overlays[r].clear();
      self.prev_row_overlays[r].extend_from_slice(&self.row_overlays[r]);
    }

    self.rendered_size = Some((w, h));

    if any_row_written {
      self.frame_buf.extend_from_slice(SYNC_END.as_bytes());
      stdout.write_all(&self.frame_buf).unwrap();
      stdout.flush().unwrap();
    }
  }

  fn listen(&mut self, stdin: &mut dyn Read, stdout: &mut dyn Write) -> CaptureEvent {
    if self.matches.is_empty() {
      return CaptureEvent::Exit;
    }

    let mut typed_hint: String = String::new();
    let has_any_hint = self
      .matches
      .iter()
      .any(|m| m.hint.as_deref().map_or(false, |h| !h.is_empty()));

    if !has_any_hint {
      return CaptureEvent::Exit;
    }

    self.render(stdout, &typed_hint);

    let mut keys = stdin.keys();
    while let Some(key) = keys.next() {
      match key {
        Ok(key) => {
          match key {
            Key::Esc => {
              if self.multi && !typed_hint.is_empty() {
                typed_hint.clear();
              } else {
                break;
              }
            }
            // Foot URL-mode cancel bindings (+ Ctrl+Space toggle-off)
            Key::Ctrl('c')
            | Key::Ctrl('g')
            | Key::Ctrl('d')
            | Key::Ctrl(' ')
            | Key::Ctrl('@')
            | Key::Ctrl('\0')
            | Key::Null => {
              break;
            }
            Key::Up | Key::Left | Key::BackTab => {
              self.prev();
            }
            Key::Down | Key::Right | Key::Char('\t') => {
              self.next();
            }
            Key::Backspace | Key::Ctrl('h') => {
              typed_hint.pop();
            }
            Key::Char(ch) => {
              match ch {
                '\n' | '\r' => match self.matches.get(self.skip).map(|m| m.text) {
                  Some(text) => {
                    self.toggle_or_choose(text, false);

                    if !self.multi {
                      return CaptureEvent::Hint;
                    }
                  }
                  _ => panic!("Match not found?"),
                },
                ' ' => {
                  if self.multi {
                    // Finalize the multi selection
                    return CaptureEvent::Hint;
                  } else {
                    // Enable the multi selection
                    self.multi = true;
                  }
                }
                key => {
                  let key_str = key.to_string();
                  let lower_key = key_str.to_lowercase();
                  let prev_len = typed_hint.len();

                  typed_hint.push_str(lower_key.as_str());

                  let selection = self
                    .matches
                    .iter()
                    .find(|mat| mat.hint.as_deref() == Some(typed_hint.as_str()))
                    .map(|mat| mat.text);

                  match selection {
                    Some(text) => {
                      self.toggle_or_choose(text, key_str != lower_key);

                      if self.multi {
                        typed_hint.clear();
                      } else {
                        return CaptureEvent::Hint;
                      }
                    }
                    None => {
                      let has_prefix = self
                        .matches
                        .iter()
                        .any(|mat| mat.hint.as_deref().map_or(false, |h| h.starts_with(&typed_hint)));

                      if !has_prefix {
                        if self.multi {
                          // Don't pollute typed_hint or drop multi selection on a stray key
                          typed_hint.truncate(prev_len);
                        } else {
                          // Instant 1-keypress exit on non-matching key (snappy!)
                          break;
                        }
                      }
                    }
                  }
                }
              }
            }
            _ => {
              // Unknown key
            }
          }
        }
        Err(err) => panic!("{}", err),
      }

      self.render(stdout, &typed_hint);
    }

    CaptureEvent::Exit
  }

  pub fn present(&mut self) -> Vec<(String, bool)> {
    let mut stdin = termion::get_tty().unwrap();

    let hints = if self.options.no_alt_screen {
      let mut stdout = stdout().into_raw_mode().unwrap();
      let res = match self.listen(&mut stdin, &mut stdout) {
        CaptureEvent::Exit => vec![],
        CaptureEvent::Hint => self.chosen.clone(),
      };
      write!(stdout, "{}", cursor::Show).unwrap();
      let _ = stdout.flush();
      res
    } else {
      let mut stdout = stdout().into_raw_mode().unwrap().into_alternate_screen().unwrap();
      let res = match self.listen(&mut stdin, &mut stdout) {
        CaptureEvent::Exit => vec![],
        CaptureEvent::Hint => self.chosen.clone(),
      };
      write!(stdout, "{}", cursor::Show).unwrap();
      let _ = stdout.flush();
      res
    };

    hints
  }
}

fn slice_line_to_width(line: &str, max_w: usize, tab_stops: &state::TabStops) -> String {
  let mut current_width = 0;
  let mut last_end = 0;

  let slice_segment = |segment: &str, base_idx: usize, current_width: &mut usize| -> Option<usize> {
    let mut iter = segment.char_indices().peekable();
    while let Some((byte_offset, ch)) = iter.next() {
      let ch_width = if ch == '\t' {
        tab_stops.tab_width_at(*current_width)
      } else if let Some(&(_, '\u{fe0f}')) = iter.peek() {
        let (fe0f_offset, _) = iter.next().unwrap();
        let end_offset = fe0f_offset + '\u{fe0f}'.len_utf8();
        unicode_width::UnicodeWidthStr::width(&segment[byte_offset..end_offset])
      } else {
        unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0)
      };

      if *current_width + ch_width > max_w {
        return Some(base_idx + byte_offset);
      }
      *current_width += ch_width;
    }
    None
  };

  for (span_start, span_end) in crate::ansi::find_iter(line) {
    if let Some(cutoff) = slice_segment(&line[last_end..span_start], last_end, &mut current_width) {
      return line[..cutoff].to_string();
    }
    last_end = span_end;
  }

  if let Some(cutoff) = slice_segment(&line[last_end..], last_end, &mut current_width) {
    return line[..cutoff].to_string();
  }

  line.to_string()
}

/// Extract visual columns `[start_col .. start_col + target_width)` from `line`,
/// preserving original foreground color / bold / italic (and optionally background) SGR attributes
/// without faint or underline resets.
fn extract_preserved_match_ansi(
  line: &str,
  start_col: usize,
  target_width: usize,
  tab_stops: &state::TabStops,
  preserve_bg: bool,
) -> String {
  let end_col = start_col + target_width;
  let mut out = String::with_capacity(target_width + 32);

  let mut active_fg: Option<String> = None;
  let mut active_bg: Option<String> = None;
  let mut active_bold = false;
  let mut active_italic = false;
  let mut emitted_prefix = false;
  let mut col = 0usize;

  let apply_sgr = |seq: &str,
                   active_fg: &mut Option<String>,
                   active_bg: &mut Option<String>,
                   active_bold: &mut bool,
                   active_italic: &mut bool,
                   inside: bool,
                   out: &mut String| {
    if !(seq.starts_with("\x1b[") && seq.ends_with('m')) {
      return;
    }
    let params = &seq[2..seq.len() - 1];
    crate::ansi::for_each_sgr_param(params, |code, full| match code {
      "" | "0" => {
        *active_fg = None;
        *active_bold = false;
        *active_italic = false;
        if preserve_bg {
          *active_bg = None;
          if inside {
            out.push_str("\x1b[39;49;22;23m");
          }
        } else if inside {
          out.push_str("\x1b[39;22;23m");
        }
      }
      "1" => {
        *active_bold = true;
        if inside {
          out.push_str("\x1b[1m");
        }
      }
      "3" => {
        *active_italic = true;
        if inside {
          out.push_str("\x1b[3m");
        }
      }
      "22" => {
        *active_bold = false;
        if inside {
          out.push_str("\x1b[22m");
        }
      }
      "23" => {
        *active_italic = false;
        if inside {
          out.push_str("\x1b[23m");
        }
      }
      "39" => {
        *active_fg = None;
        if inside {
          out.push_str("\x1b[39m");
        }
      }
      "38" => {
        *active_fg = Some(full.to_string());
        if inside {
          out.push_str("\x1b[");
          out.push_str(full);
          out.push('m');
        }
      }
      "49" if preserve_bg => {
        *active_bg = None;
        if inside {
          out.push_str("\x1b[49m");
        }
      }
      "48" if preserve_bg => {
        *active_bg = Some(full.to_string());
        if inside {
          out.push_str("\x1b[");
          out.push_str(full);
          out.push('m');
        }
      }
      _ => {
        if let Ok(n) = code.parse::<u16>() {
          if (30..=37).contains(&n) || (90..=97).contains(&n) {
            *active_fg = Some(full.to_string());
            if inside {
              out.push_str("\x1b[");
              out.push_str(full);
              out.push('m');
            }
          } else if preserve_bg && ((40..=47).contains(&n) || (100..=107).contains(&n)) {
            *active_bg = Some(full.to_string());
            if inside {
              out.push_str("\x1b[");
              out.push_str(full);
              out.push('m');
            }
          }
        }
      }
    });
  };

  let emit_initial_sgr = |active_fg: &Option<String>,
                          active_bg: &Option<String>,
                          active_bold: bool,
                          active_italic: bool,
                          out: &mut String| {
    if active_bold {
      out.push_str("\x1b[1m");
    }
    if active_italic {
      out.push_str("\x1b[3m");
    }
    if let Some(ref fg) = active_fg {
      out.push_str("\x1b[");
      out.push_str(fg);
      out.push('m');
    }
    if let Some(ref bg) = active_bg {
      out.push_str("\x1b[");
      out.push_str(bg);
      out.push('m');
    }
  };

  let process_segment = |segment: &str,
                         col: &mut usize,
                         emitted_prefix: &mut bool,
                         active_fg: &Option<String>,
                         active_bg: &Option<String>,
                         active_bold: bool,
                         active_italic: bool,
                         out: &mut String|
   -> bool {
    let mut iter = segment.char_indices().peekable();
    while let Some((byte_offset, ch)) = iter.next() {
      if *col >= end_col {
        return true;
      }

      if ch == '\t' {
        let w = tab_stops.tab_width_at(*col);
        for _ in 0..w {
          if *col >= start_col && *col < end_col {
            if !*emitted_prefix {
              emit_initial_sgr(active_fg, active_bg, active_bold, active_italic, out);
              *emitted_prefix = true;
            }
            out.push(' ');
          }
          *col += 1;
        }
      } else if let Some(&(fe0f_offset, '\u{fe0f}')) = iter.peek() {
        let end_offset = fe0f_offset + '\u{fe0f}'.len_utf8();
        let cluster = &segment[byte_offset..end_offset];
        let w = unicode_width::UnicodeWidthStr::width(cluster);
        iter.next();
        if *col >= start_col && *col + w <= end_col {
          if !*emitted_prefix {
            emit_initial_sgr(active_fg, active_bg, active_bold, active_italic, out);
            *emitted_prefix = true;
          }
          out.push_str(cluster);
        }
        *col += w;
      } else {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if *col >= start_col && *col + w <= end_col {
          if !*emitted_prefix {
            emit_initial_sgr(active_fg, active_bg, active_bold, active_italic, out);
            *emitted_prefix = true;
          }
          out.push(ch);
        }
        *col += w;
      }
    }
    *col >= end_col
  };

  let mut last_end = 0;
  for (span_start, span_end) in crate::ansi::find_iter(line) {
    if process_segment(
      &line[last_end..span_start],
      &mut col,
      &mut emitted_prefix,
      &active_fg,
      &active_bg,
      active_bold,
      active_italic,
      &mut out,
    ) {
      return out;
    }
    let inside = emitted_prefix && col < end_col;
    apply_sgr(
      &line[span_start..span_end],
      &mut active_fg,
      &mut active_bg,
      &mut active_bold,
      &mut active_italic,
      inside,
      &mut out,
    );
    last_end = span_end;
  }

  process_segment(
    &line[last_end..],
    &mut col,
    &mut emitted_prefix,
    &active_fg,
    &active_bg,
    active_bold,
    active_italic,
    &mut out,
  );
  out
}

fn style_ansi_line(s: &str, faint: bool, bg_color: Option<&dyn color::Color>, tab_stops: &state::TabStops) -> String {
  let has_tabs = s.contains('\t');
  if !has_tabs && !faint && bg_color.is_none() {
    return s.to_string();
  }

  let mut prefix = String::new();
  let mut suffix = String::new();

  if faint {
    prefix.push_str("\x1b[2m");
    suffix.push_str("\x1b[22m");
  }

  let bg_seq = bg_color.map(|bg| format!("{}", color::Bg(bg)));
  if let Some(ref bg) = bg_seq {
    prefix.push_str(bg);
    suffix.push_str("\x1b[K");
    suffix.push_str(format!("{}", color::Bg(color::Reset)).as_str());
  }

  let mut result = String::with_capacity(s.len() + prefix.len() + suffix.len() + 16);
  result.push_str(&prefix);

  let mut col = 0;
  let push_segment = |segment: &str, out: &mut String, col: &mut usize| {
    if has_tabs {
      for (i, part) in segment.split('\t').enumerate() {
        if i > 0 {
          let spaces = tab_stops.tab_width_at(*col);
          for _ in 0..spaces {
            out.push(' ');
          }
          *col += spaces;
        }
        out.push_str(part);
        *col += unicode_width::UnicodeWidthStr::width(part);
      }
    } else {
      out.push_str(segment);
    }
  };

  let mut last_end = 0;
  for (span_start, span_end) in crate::ansi::find_iter(s) {
    push_segment(&s[last_end..span_start], &mut result, &mut col);
    let seq = &s[span_start..span_end];
    result.push_str(seq);

    if (faint || bg_seq.is_some()) && seq.starts_with("\x1b[") && seq.ends_with('m') {
      let params = &seq[2..seq.len() - 1];
      let mut restore_faint = false;
      let mut clear_bold_first = false;
      let mut restore_bg = false;

      crate::ansi::for_each_sgr_param(params, |code, _full| match code {
        "" | "0" => {
          restore_faint = faint;
          restore_bg = bg_seq.is_some();
        }
        "1" => {
          if faint {
            restore_faint = true;
            clear_bold_first = true;
          }
        }
        "22" => {
          if faint {
            restore_faint = true;
          }
        }
        "49" => {
          if bg_seq.is_some() {
            restore_bg = true;
          }
        }
        _ => {}
      });

      if clear_bold_first {
        result.push_str("\x1b[22;2m");
      } else if restore_faint {
        result.push_str("\x1b[2m");
      }
      if restore_bg {
        if let Some(ref bg) = bg_seq {
          result.push_str(bg);
        }
      }
    }

    last_end = span_end;
  }

  push_segment(&s[last_end..], &mut result, &mut col);
  result.push_str(&suffix);
  result
}

#[cfg(test)]
mod tests {
  use super::*;

  fn split(output: &str) -> Vec<&str> {
    output.split("\n").collect::<Vec<&str>>()
  }

  fn make_test_view<'a>(state: &'a state::State<'a>, multi: bool, reverse: bool, options: ViewOptions) -> View<'a> {
    View::new_with_options(
      state,
      multi,
      reverse,
      false,
      false,
      false,
      "left",
      colors::get_color("default"),
      colors::get_color("default"),
      colors::get_color("default"),
      colors::get_color("default"),
      colors::get_color("default"),
      colors::get_color("default"),
      None,
      None,
      colors::get_color("default"),
      colors::get_color("default"),
      options,
    )
  }

  #[test]
  fn hint_text() {
    let lines = split("lorem 127.0.0.1 lorem");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);
    let mut view = make_test_view(&state, false, false, ViewOptions::default());

    let result = view.make_hint_text("a");
    assert_eq!(result, "a".to_string());

    view.contrast = true;
    let result = view.make_hint_text("a");
    assert_eq!(result, "[a]".to_string());
  }

  #[test]
  fn test_slice_line_to_width() {
    let tabs = state::TabStops::default();
    assert_eq!(slice_line_to_width("hello", 3, &tabs), "hel");
    assert_eq!(slice_line_to_width("\x1b[31mhello\x1b[m", 3, &tabs), "\x1b[31mhel");
    assert_eq!(
      slice_line_to_width("hello \x1b[31mworld\x1b[m", 8, &tabs),
      "hello \x1b[31mwo"
    );
    assert_eq!(slice_line_to_width("\tmodified", 12, &tabs), "\tmodi");
    assert_eq!(slice_line_to_width("a\tmodified", 12, &tabs), "a\tmodi");
    assert_eq!(
      slice_line_to_width("\x1b]8;id=123;https://example.com\x1b\\hello\x1b]8;;\x1b\\", 3, &tabs),
      "\x1b]8;id=123;https://example.com\x1b\\hel"
    );
    assert_eq!(slice_line_to_width("\x1b(Bhello", 3, &tabs), "\x1b(Bhel");
    assert_eq!(slice_line_to_width("⚠️bc", 2, &tabs), "⚠️");
    assert_eq!(slice_line_to_width("⚠️bc", 1, &tabs), "");
  }

  #[test]
  fn test_slice_line_to_width_custom_tabs() {
    let tabs = state::TabStops::new(2);
    assert_eq!(slice_line_to_width("\tmodified", 6, &tabs), "\tmodi");
  }

  #[test]
  fn test_extract_preserved_match_ansi() {
    let tabs = state::TabStops::default();
    let line = "see \x1b[48;2;15;20;25m\x1b[38;2;130;170;255mhttps://example.com\x1b[0m end";
    assert_eq!(
      extract_preserved_match_ansi(line, 4, 19, &tabs, false),
      "\x1b[38;2;130;170;255mhttps://example.com"
    );
    assert_eq!(
      extract_preserved_match_ansi(line, 4, 19, &tabs, true),
      "\x1b[38;2;130;170;255m\x1b[48;2;15;20;25mhttps://example.com"
    );

    // Inline reset inside match should reset fg/bold/italic without emitting full \x1b[0m (which would kill underline)
    let line2 = "go \x1b[32mfoo/\x1b[0mbar end";
    assert_eq!(
      extract_preserved_match_ansi(line2, 3, 7, &tabs, false),
      "\x1b[32mfoo/\x1b[39;22;23mbar"
    );
  }

  #[test]
  fn test_listen_with_none_hints() {
    let lines = split("lorem 127.0.0.1 lorem");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);
    let mut view = make_test_view(&state, false, false, ViewOptions::default());
    view.matches = vec![state::Match {
      x: 0,
      y: 0,
      visual_x: 0,
      pattern: "test",
      text: "lorem",
      hint: None,
    }];

    let mut stdin = std::io::empty();
    let mut stdout = Vec::new();
    let result = view.listen(&mut stdin, &mut stdout);
    assert!(matches!(result, CaptureEvent::Exit));
  }

  #[test]
  fn test_style_ansi_line() {
    let tabs = state::TabStops::default();
    assert_eq!(
      style_ansi_line(
        "\x1b[1mBold\x1b[0m plain \x1b[0;32mgreen\x1b[22m end",
        true,
        None,
        &tabs
      ),
      "\x1b[2m\x1b[1m\x1b[22;2mBold\x1b[0m\x1b[2m plain \x1b[0;32m\x1b[2mgreen\x1b[22m\x1b[2m end\x1b[22m"
    );

    // 24-bit RGB parameters (like 38;2;0;1;22) are not mistaken for SGR 0, 1, or 22
    assert_eq!(
      style_ansi_line("\x1b[38;2;0;1;22mtext\x1b[39m", true, None, &tabs),
      "\x1b[2m\x1b[38;2;0;1;22mtext\x1b[39m\x1b[22m"
    );

    // Background color restores after \x1b[0m, \x1b[49m, and emits \x1b[K BCE before reset
    let bg = colors::get_color("black");
    let bg_seq = format!("{}", color::Bg(&*bg));
    let bg_reset = format!("{}", color::Bg(color::Reset));
    assert_eq!(
      style_ansi_line("hello \x1b[44mblue\x1b[49m world", false, Some(&*bg), &tabs),
      format!(
        "{bg}hello \x1b[44mblue\x1b[49m{bg} world\x1b[K{reset}",
        bg = bg_seq,
        reset = bg_reset
      )
    );

    // Tabs expand to 8-col tab stops by default
    assert_eq!(style_ansi_line("a\tb", true, None, &tabs), "\x1b[2ma       b\x1b[22m");

    // Custom 2-col tab stops expand \t to 2 cols (or stays in place)
    let tabs2 = state::TabStops::new(2);
    assert_eq!(style_ansi_line("\ta", false, None, &tabs2), "  a");
    assert_eq!(style_ansi_line("a\tb", false, None, &tabs2), "a b");
  }

  #[test]
  fn test_empty_reverse_and_multi_toggle() {
    let lines = split("no matches here");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);
    let mut view = make_test_view(&state, true, true, ViewOptions::default());
    assert_eq!(view.skip, 0);
    view.next();
    assert_eq!(view.skip, 0);

    view.toggle_or_choose("item1", false);
    assert_eq!(view.chosen.len(), 1);
    view.toggle_or_choose("item1", false);
    assert_eq!(view.chosen.len(), 0);
  }

  #[test]
  fn test_fast_two_char_hint_and_buffered_render() {
    let lines = split("127.0.0.1 127.0.0.2 127.0.0.3 127.0.0.4 127.0.0.5");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);
    let mut view = make_test_view(&state, false, false, ViewOptions::default());

    // With alphabet "abcd" and 5 matches, hints are ["a", "b", "c", "da", "db"].
    // Sending both characters "db" in a single buffer tests that no keystrokes are dropped between iterations.
    let mut stdin = "db".as_bytes();
    let mut stdout = Vec::new();
    let result = view.listen(&mut stdin, &mut stdout);
    assert!(!stdout.is_empty());
    let rendered = String::from_utf8_lossy(&stdout);
    assert!(rendered.contains(SYNC_START), "Frame should use synchronized output");
    assert!(rendered.contains(SYNC_END), "Frame should close synchronized output");
    match result {
      CaptureEvent::Hint => {
        assert_eq!(view.chosen.len(), 1);
        assert_eq!(view.chosen[0].0, "127.0.0.5");
      }
      CaptureEvent::Exit => panic!("Expected Hint, got Exit"),
    }
  }

  #[test]
  fn test_live_prefix_filtering_and_instant_invalid_key_exit() {
    let lines = split("127.0.0.1 127.0.0.2 127.0.0.3 127.0.0.4 127.0.0.5");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);

    // Invalid first key 'z' exits immediately on 1 keypress even when longest hint len is 2
    let mut view = make_test_view(&state, false, false, ViewOptions::default());
    let mut stdin = "z".as_bytes();
    let mut stdout = Vec::new();
    let result = view.listen(&mut stdin, &mut stdout);
    assert!(matches!(result, CaptureEvent::Exit));

    // Ctrl+c cancels cleanly
    let mut view_ctrl = make_test_view(&state, false, false, ViewOptions::default());
    let mut stdin_ctrl = b"\x03".as_slice();
    let mut stdout_ctrl = Vec::new();
    let result_ctrl = view_ctrl.listen(&mut stdin_ctrl, &mut stdout_ctrl);
    assert!(matches!(result_ctrl, CaptureEvent::Exit));

    // Ctrl+g cancels cleanly (foot cancel binding)
    let mut view_g = make_test_view(&state, false, false, ViewOptions::default());
    let mut stdin_g = b"\x07".as_slice();
    let mut stdout_g = Vec::new();
    let result_g = view_g.listen(&mut stdin_g, &mut stdout_g);
    assert!(matches!(result_g, CaptureEvent::Exit));

    // Ctrl+Space (\x00) cancels cleanly
    let mut view_nul = make_test_view(&state, false, false, ViewOptions::default());
    let mut stdin_nul = b"\x00".as_slice();
    let mut stdout_nul = Vec::new();
    let result_nul = view_nul.listen(&mut stdin_nul, &mut stdout_nul);
    assert!(matches!(result_nul, CaptureEvent::Exit));

    // Prefix 'd' hides non-matching hints ('a', 'b', 'c') in the filtered frame
    let mut view_filter = make_test_view(&state, false, false, ViewOptions::default());
    let mut filtered_out = Vec::new();
    view_filter.render(&mut filtered_out, "d");
    let filtered_str = String::from_utf8_lossy(&filtered_out);
    // In filtered render, only "da" and "db" badges should be rendered with dimmed 'd' prefix
    assert!(filtered_str.contains("\x1b[2md\x1b[22m"));
  }

  #[test]
  fn test_foot_style_underline_and_preserve() {
    let lines = split("check \x1b[36mhttps://example.com\x1b[0m now");
    let custom = [].to_vec();
    let state = state::State::new(&lines, "foot", &custom);
    let opts = ViewOptions {
      preserve_match_fg: true,
      bg_is_default: true,
      underline_seq: parse_underline_style("single"),
      underline_color_seq: Some(colors::underline_color_seq("yellow")),
      hint_bold: true,
      select_on_nav: true,
      no_default_patterns: false,
      no_alt_screen: false,
    };
    let mut view = make_test_view(&state, false, false, opts);
    let mut out = Vec::new();
    view.render(&mut out, "");
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("\x1b[4m"), "Foot style should underline match");
    assert!(s.contains("\x1b[58;5;3m"), "Foot style should apply underline color");
    assert!(
      s.contains("\x1b[36mhttps://example.com"),
      "Preserve fg should keep cyan color"
    );
    assert!(s.contains("\x1b[1ms\x1b[22m"), "Hint badge should be bold");
  }

  #[test]
  fn test_delta_row_redraw_minimizes_tmux_bytes() {
    let mut lines_owned = Vec::new();
    for i in 0..20 {
      if i == 2 {
        lines_owned.push("row2 127.0.0.1 here".to_string());
      } else if i == 10 {
        lines_owned.push("row10 127.0.0.2 here".to_string());
      } else {
        lines_owned.push(format!("plain background line number {} with filler text", i));
      }
    }
    let lines: Vec<&str> = lines_owned.iter().map(|s| s.as_str()).collect();
    let custom = [].to_vec();
    let state = state::State::new(&lines, "abcd", &custom);
    let mut view = make_test_view(&state, false, false, ViewOptions::default());

    let mut frame1 = Vec::new();
    view.render(&mut frame1, "");
    assert!(!frame1.is_empty());

    // Re-rendering identical state writes 0 bytes!
    let mut frame_noop = Vec::new();
    view.render(&mut frame_noop, "");
    assert_eq!(frame_noop.len(), 0, "Identical frame should emit 0 bytes");

    // Moving selection from row 2 to row 10 should ONLY emit those 2 rows (tiny fraction of Frame 1)
    view.next();
    let mut frame2 = Vec::new();
    view.render(&mut frame2, "");
    assert!(
      frame2.len() < frame1.len() / 3,
      "Delta frame ({} bytes) should be much smaller than full frame ({} bytes)",
      frame2.len(),
      frame1.len()
    );
  }

  #[test]
  fn test_render_vis_file() {
    if let Ok(content) = std::fs::read_to_string("/usr/local/google/home/sselcuk/vis.txt") {
      let lines = split(&content);
      let custom = vec![
        r"~?/{0,3}(?:[\w.*${}:@+~%]+(?:[=\-][\w.*${}:@+~%]+)*/)+(?:[\w.*${}:@+~%]+(?:[?@=\-][\w.*${}:@+~%]*)*)?",
        r"\b[a-z]{7,12}\b",
      ];
      let state = state::State::new(&lines, "qwerty", &custom);

      let mut view = View::new(
        &state,
        false,
        true,
        true,
        false,
        true,
        "off_left",
        colors::get_color("#2E3440"),
        colors::get_color("#88C0D0"),
        colors::get_color("yellow"),
        colors::get_color("black"),
        colors::get_color("#66FF33"),
        colors::get_color("default"),
        Some(colors::get_color("#2A3141")),
        None,
        colors::get_color("#2E3440"),
        colors::get_color("#FF6633"),
      );

      // Verify key matches in the nvim buffer
      let path_match = view
        .matches
        .iter()
        .find(|m| m.text == "~/.dotfiles/bin/tmux-sync-clipboard" && m.y == 7);
      assert!(path_match.is_some(), "tmux-sync-clipboard on line 7 must be matched");
      assert!(path_match.unwrap().hint.is_some(), "Match must get a hint");

      let clipboard_match = view.matches.iter().find(|m| m.text == "clipboard" && m.y == 21);
      assert!(clipboard_match.is_some(), "clipboard on line 21 must be matched");
      assert!(
        clipboard_match.unwrap().hint.is_some(),
        "clipboard match must get a hint"
      );

      // Verify style_ansi_line behavior:
      let alt_bg = colors::get_color("#2A3141");
      let styled7 = style_ansi_line(lines[7], true, Some(&*alt_bg), &state.tab_stops);
      assert!(styled7.contains("\x1b[48;2;42;49;65m"));
      assert!(styled7.contains("\x1b[48;2;37;42;46m"));

      let styled21 = style_ansi_line(lines[21], true, Some(&*alt_bg), &state.tab_stops);
      assert!(styled21.contains("\x1b[48;2;42;49;65m"));
      assert!(styled21.contains("\x1b[48;2;15;20;25m"));
      assert!(styled21.contains("\x1b[48;2;37;42;46m"));

      let mut stdin = std::io::empty();
      let mut stdout = Vec::new();
      let result = view.listen(&mut stdin, &mut stdout);
      assert!(matches!(result, CaptureEvent::Exit));
      assert!(!stdout.is_empty());
    }
  }
}
