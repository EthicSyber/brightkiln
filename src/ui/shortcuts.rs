//! Keyboard shortcuts: chords bound to commands in scopes, how they are matched against keys (text editors first),
//! how menus show them, and the shortcuts text that saves and loads them.

use super::menus::{CommandId, Platform};
use super::{Ui, UiError, UiEvent, UiEventKind, WidgetId, WidgetKind, ROOT};
use crate::actions::Mods;
use crate::keys::{
    BK_K_A, BK_K_BACKSPACE, BK_K_C, BK_K_DELETE, BK_K_DOWN, BK_K_END, BK_K_ESCAPE, BK_K_HOME, BK_K_KP_ENTER, BK_K_LEFT,
    BK_K_PAGEDOWN, BK_K_PAGEUP, BK_K_RETURN, BK_K_RIGHT, BK_K_TAB, BK_K_UP, BK_K_V, BK_K_X, BK_K_Y, BK_K_Z, KEYS,
};
use std::fmt;

const HEADER: &str = "brightkiln shortcuts 1";
/// The most shortcuts one command can have.
pub(super) const MAX_BINDINGS: usize = 32;
/// The longest command or scope name, in bytes.
pub(super) const MAX_NAME: usize = 64;

/// A key with the modifiers that must be held with it, for a shortcut. `primary` is the platform's command
/// modifier: Cmd on a Mac ([`Platform::Mac`]) and Ctrl elsewhere, so one table serves both. Modifiers must match
/// exactly (Ctrl+S does not fire on Ctrl+Shift+S).
///
/// ```
/// use brightkiln::actions::Mods;
/// use brightkiln::keys::BK_K_S;
/// use brightkiln::ui::Chord;
/// let save = Chord::parse("primary+shift+s").unwrap();
/// assert_eq!(save, Chord { key: BK_K_S, mods: Mods::SHIFT, primary: true });
/// assert_eq!(save.to_string(), "primary+shift+s");
/// assert!(Chord::parse("ctrl+lshift").is_err()); // a modifier key cannot be the key
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    /// The key (`BK_K_*`); never a modifier key.
    pub key: i32,
    /// Modifiers that must be held besides the primary one.
    pub mods: Mods,
    /// Whether the platform's primary modifier must be held too.
    pub primary: bool,
}

impl Chord {
    /// `key` with `mods` held.
    pub fn new(key: i32, mods: Mods) -> Chord {
        Chord { key, mods, primary: false }
    }

    /// `key` with the primary modifier (Cmd on a Mac, Ctrl elsewhere) and `mods` held.
    pub fn primary(key: i32, mods: Mods) -> Chord {
        Chord { key, mods, primary: true }
    }

    /// Read a chord's text: modifiers and the key joined by `+` (`primary+s`, `ctrl+shift+z`, `f5`). The modifiers
    /// are `primary`, `ctrl`, `shift`, `alt` and `super`; the key is named as in bindings text (its Python constant in
    /// lower case without `K_`: `s`, `f10`, `pageup`, `kp_plus`).
    pub fn parse(text: &str) -> Result<Chord, super::UiError> {
        Chord::parse_text(text).map_err(super::UiError::Shortcut)
    }

    fn parse_text(text: &str) -> Result<Chord, String> {
        let word = text.trim();
        let mut parts: Vec<&str> = word.split('+').collect();
        let last = parts.pop().unwrap_or("");
        let (mut mods, mut primary) = (Mods::NONE, false);
        for p in parts {
            if p == "primary" {
                if primary {
                    return Err(format!("\"{word}\" names primary twice"));
                }
                primary = true;
                continue;
            }
            let m =
                crate::actions::text::MOD_NAMES.iter().find(|(n, _)| *n == p).map(|&(_, m)| m).ok_or_else(|| {
                    format!("\"{p}\" in \"{word}\" is not a modifier (primary, ctrl, shift, alt, super)")
                })?;
            if mods.contains(m) {
                return Err(format!("\"{word}\" names {p} twice"));
            }
            mods = mods | m;
        }
        if last.is_empty() {
            return Err(format!("\"{word}\" has no key"));
        }
        let key = crate::actions::text::key_of(last)?;
        let c = Chord { key, mods, primary };
        c.check()?;
        Ok(c)
    }

    /// Whether the chord can be bound: a known key that is not a modifier key.
    pub(super) fn check(&self) -> Result<(), String> {
        if !KEYS.iter().any(|k| k.code == self.key) {
            return Err(format!("{} is not a key code", self.key));
        }
        if !Mods::of_key(self.key).is_empty() {
            return Err("a modifier key cannot be a shortcut's key".to_string());
        }
        Ok(())
    }

    /// The key and the modifiers it needs on `platform`.
    pub(crate) fn resolve(&self, platform: Platform) -> (i32, Mods) {
        let p = match (self.primary, platform) {
            (false, _) => Mods::NONE,
            (true, Platform::Mac) => Mods::SUPER,
            (true, Platform::Other) => Mods::CTRL,
        };
        (self.key, self.mods | p)
    }

    /// Whether two chords would be the same keys on either platform.
    pub(super) fn collides(&self, other: &Chord) -> bool {
        [Platform::Mac, Platform::Other].iter().any(|&p| self.resolve(p) == other.resolve(p))
    }

    /// How a menu shows the chord on `platform`: "Ctrl+Shift+Z" elsewhere, "Shift+Cmd+Z" on a Mac (whose modifiers
    /// are Control, Option, Shift and Cmd, in that order).
    pub fn label(&self, platform: Platform) -> String {
        let (key, m) = self.resolve(platform);
        let names: &[(Mods, &str)] = match platform {
            Platform::Mac => {
                &[(Mods::CTRL, "Control"), (Mods::ALT, "Option"), (Mods::SHIFT, "Shift"), (Mods::SUPER, "Cmd")]
            }
            Platform::Other => {
                &[(Mods::CTRL, "Ctrl"), (Mods::SHIFT, "Shift"), (Mods::ALT, "Alt"), (Mods::SUPER, "Super")]
            }
        };
        let mut s: String = names.iter().filter(|(x, _)| m.contains(*x)).map(|(_, n)| format!("{n}+")).collect();
        s.push_str(&crate::actions::label::key_label(key));
        s
    }
}

impl fmt::Display for Chord {
    /// The chord's text, which [`Chord::parse`] reads back: modifiers in the order primary, ctrl, shift, alt, super.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.primary {
            f.write_str("primary+")?;
        }
        for (n, m) in crate::actions::text::MOD_NAMES {
            if self.mods.contains(m) {
                write!(f, "{n}+")?;
            }
        }
        f.write_str(&crate::actions::text::key_name(self.key).unwrap_or_else(|| format!("#{}", self.key)))
    }
}

/// Where a shortcut works.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Scope {
    /// Anywhere (but in a modal dialog, which allows only its own).
    Global,
    /// While the focus is on this widget or inside it (a viewport, a panel). Inner scopes win over outer ones and
    /// over global shortcuts.
    Widget(WidgetId),
}

/// Why shortcuts text could not be read: the line (from 1) and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutError {
    /// The line, from 1 (0 for the text as a whole).
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ShortcutError {}

/// Whether a name can name a command or a scope: 1 to 64 bytes of ASCII letters, digits, `.`, `_` and `-`.
pub(super) fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Keys a focused text editor keeps for itself with these modifiers held.
fn text_takes(code: i32, mods: Mods, platform: Platform) -> bool {
    let cmd = mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER);
    let alt_only = mods.contains(Mods::ALT) && !cmd;
    if (!cmd && !mods.contains(Mods::ALT)) || (alt_only && platform == Platform::Mac) {
        return true; // typing (Option types characters on a Mac)
    }
    if cmd && matches!(code, BK_K_A | BK_K_C | BK_K_X | BK_K_V | BK_K_Z | BK_K_Y) {
        return true;
    }
    matches!(
        code,
        BK_K_LEFT
            | BK_K_RIGHT
            | BK_K_UP
            | BK_K_DOWN
            | BK_K_HOME
            | BK_K_END
            | BK_K_PAGEUP
            | BK_K_PAGEDOWN
            | BK_K_BACKSPACE
            | BK_K_DELETE
            | BK_K_RETURN
            | BK_K_KP_ENTER
            | BK_K_TAB
            | BK_K_ESCAPE
    )
}

impl Ui {
    /// Check a new binding against the table: `Err` names the command already using the keys in that scope.
    fn bind_check(&self, cmd: CommandId, chord: &Chord, scope: Scope) -> Result<(), String> {
        for (i, c) in self.menus.commands.iter().enumerate() {
            for (other, s) in &c.binds {
                if *s == scope && other.collides(chord) {
                    let who = CommandId(i as u32 + 1);
                    return Err(if who == cmd {
                        format!("{chord} is already a shortcut of this command in that scope")
                    } else {
                        format!("{chord} is already bound to {} in that scope", self.command_label(who))
                    });
                }
            }
        }
        Ok(())
    }

    /// A command's name for messages (or "command #N").
    pub(super) fn command_label(&self, id: CommandId) -> String {
        match self.command_name(id) {
            Some(n) => n.to_string(),
            None => format!("command #{}", id.0),
        }
    }

    /// Bind a shortcut to a command in a scope. Refused ([`UiError::Shortcut`], naming the other command) when the
    /// chord is already bound in that scope, on either platform (so `primary+s` and `ctrl+s` collide); the same
    /// chord in an inner scope is allowed and wins there. A command has at most 32 shortcuts.
    ///
    /// ```
    /// use brightkiln::actions::Mods;
    /// use brightkiln::keys::BK_K_S;
    /// use brightkiln::ui::{Chord, Scope, Ui, UiEventKind};
    /// let mut ui = Ui::new(300, 200);
    /// let save = ui.add_command(Some("file.save")).unwrap();
    /// ui.bind_shortcut(save, Chord::primary(BK_K_S, Mods::NONE), Scope::Global).unwrap();
    /// let other = ui.add_command(Some("other")).unwrap();
    /// assert!(ui.bind_shortcut(other, Chord::new(BK_K_S, Mods::CTRL), Scope::Global).is_err());
    /// ui.set_platform(brightkiln::ui::Platform::Other);
    /// assert!(ui.key(BK_K_S, true, Mods::CTRL));
    /// assert_eq!(ui.poll().map(|e| e.kind), Some(UiEventKind::Command { command: save }));
    /// ```
    pub fn bind_shortcut(&mut self, cmd: CommandId, chord: Chord, scope: Scope) -> Result<(), UiError> {
        self.command_ref(cmd)?;
        chord.check().map_err(UiError::Shortcut)?;
        if let Scope::Widget(w) = scope {
            self.node(w)?;
        }
        check_count(self.command_ref(cmd)?.binds.len())?;
        self.bind_check(cmd, &chord, scope).map_err(UiError::Shortcut)?;
        self.command_mut(cmd)?.binds.push((chord, scope));
        self.draw_dirty = true;
        Ok(())
    }

    /// Remove a shortcut from a command; whether it had it.
    pub fn unbind_shortcut(&mut self, cmd: CommandId, chord: Chord, scope: Scope) -> Result<bool, UiError> {
        let c = self.command_mut(cmd)?;
        let before = c.binds.len();
        c.binds.retain(|&(k, s)| !(k == chord && s == scope));
        let removed = c.binds.len() != before;
        self.draw_dirty |= removed;
        Ok(removed)
    }

    /// Remove every shortcut of a command.
    pub fn clear_shortcuts(&mut self, cmd: CommandId) -> Result<(), UiError> {
        self.command_mut(cmd)?.binds.clear();
        self.draw_dirty = true;
        Ok(())
    }

    /// A command's shortcuts, in the order they were bound.
    pub fn shortcuts(&self, cmd: CommandId) -> Result<Vec<(Chord, Scope)>, UiError> {
        Ok(self.command_ref(cmd)?.binds.clone())
    }

    /// Name a widget's scope for the shortcuts text (`[canvas] tool.brush = b`), or take the name away; names are
    /// as command names are (letters, digits, `.`, `_`, `-`) and unique.
    pub fn set_scope_name(&mut self, widget: WidgetId, name: Option<&str>) -> Result<(), UiError> {
        self.node(widget)?;
        match name {
            None => {
                self.menus.scope_names.remove(&widget);
            }
            Some(n) => {
                super::check(name_ok(n), "a scope name is 1 to 64 letters, digits, '.', '_' or '-'")?;
                let taken = self.menus.scope_names.iter().any(|(&w, s)| w != widget && s == n);
                super::check(!taken, "that scope name is taken")?;
                self.menus.scope_names.insert(widget, n.to_string());
            }
        }
        Ok(())
    }

    /// A widget's scope name.
    pub fn scope_name(&self, widget: WidgetId) -> Option<&str> {
        self.menus.scope_names.get(&widget).map(|s| s.as_str())
    }

    /// How a menu would show a chord on this UI's platform ("Ctrl+S", or "Cmd+S" on a Mac).
    pub fn shortcut_label(&self, chord: Chord) -> String {
        chord.label(self.menus.platform)
    }

    /// The shortcuts of every named command as text, for user settings: one line per command and scope, in command
    /// order, `none` for a named command without shortcuts. Shortcuts in unnamed scopes and of unnamed commands are
    /// left out. [`Ui::set_shortcuts_text`] reads it back.
    ///
    /// ```text
    /// brightkiln shortcuts 1
    /// file.save = primary+s
    /// edit.redo = primary+shift+z, primary+y
    /// [canvas] tool.brush = b
    /// view.grid = none
    /// ```
    pub fn shortcuts_text(&self) -> String {
        let mut out = format!("{HEADER}\n");
        for c in &self.menus.commands {
            let Some(name) = &c.name else { continue };
            let mut scopes: Vec<Scope> = Vec::new();
            for (_, s) in &c.binds {
                let named = match s {
                    Scope::Global => true,
                    Scope::Widget(w) => self.menus.scope_names.contains_key(w),
                };
                if named && !scopes.contains(s) {
                    scopes.push(*s);
                }
            }
            if scopes.is_empty() {
                out.push_str(&format!("{name} = none\n"));
            }
            for s in scopes {
                let chords: Vec<String> = c.binds.iter().filter(|(_, b)| *b == s).map(|(k, _)| k.to_string()).collect();
                let prefix = match s {
                    Scope::Global => String::new(),
                    Scope::Widget(w) => format!("[{}] ", self.menus.scope_names[&w]),
                };
                out.push_str(&format!("{prefix}{name} = {}\n", chords.join(", ")));
            }
        }
        out
    }

    /// Read shortcuts text (as [`Ui::shortcuts_text`] writes it): every command it lists gets exactly the shortcuts
    /// its lines give (in named scopes; its shortcuts in unnamed scopes are kept), and commands it does not list keep
    /// theirs. The first line is `brightkiln shortcuts 1`; `#` starts a comment; a line is `[scope] name = chords`
    /// (the scope optional), the chords separated by `,`, or `none`. Unknown commands and scopes, bad chords, a
    /// command and scope given twice and shortcuts that would collide are errors; with any error nothing changes.
    pub fn set_shortcuts_text(&mut self, text: &str) -> Result<(), ShortcutError> {
        let fail = |line: usize, message: String| ShortcutError { line, message };
        let mut header = false;
        // (command index, scope) -> (line, chords)
        let mut given: Vec<(usize, Scope, usize, Vec<Chord>)> = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if !header {
                if line != HEADER {
                    return Err(fail(line_no, format!("the first line must be \"{HEADER}\"")));
                }
                header = true;
                continue;
            }
            let Some((left, right)) = line.split_once('=') else {
                return Err(fail(line_no, "expected \"name = chords\"".to_string()));
            };
            let left = left.trim();
            let (scope, name) = match left.strip_prefix('[') {
                Some(rest) => {
                    let Some((s, n)) = rest.split_once(']') else {
                        return Err(fail(line_no, "a scope is written [name]".to_string()));
                    };
                    let s = s.trim();
                    let w = self.menus.scope_names.iter().find(|(_, v)| v.as_str() == s).map(|(&w, _)| w);
                    let Some(w) = w else { return Err(fail(line_no, format!("no scope is named \"{s}\""))) };
                    (Scope::Widget(w), n.trim())
                }
                None => (Scope::Global, left),
            };
            let Some(ci) = self.menus.commands.iter().position(|c| c.name.as_deref() == Some(name)) else {
                return Err(fail(line_no, format!("no command is named \"{name}\"")));
            };
            if given.iter().any(|g| g.0 == ci && g.1 == scope) {
                return Err(fail(line_no, format!("{name} is given twice in that scope")));
            }
            let right = right.trim();
            let mut chords = Vec::new();
            if right != "none" {
                for word in right.split(',') {
                    let c = Chord::parse_text(word).map_err(|m| fail(line_no, m))?;
                    if chords.contains(&c) {
                        return Err(fail(line_no, format!("{c} is given twice")));
                    }
                    chords.push(c);
                }
            }
            if chords.len() > MAX_BINDINGS {
                return Err(fail(line_no, format!("a command has at most {MAX_BINDINGS} shortcuts")));
            }
            given.push((ci, scope, line_no, chords));
        }
        if !header {
            return Err(fail(0, format!("the text is empty: it must start with \"{HEADER}\"")));
        }
        // The new table: listed commands lose their shortcuts in named scopes (and the global one), then get the
        // given ones.
        let named = |s: &Scope| match s {
            Scope::Global => true,
            Scope::Widget(w) => self.menus.scope_names.contains_key(w),
        };
        let mut table: Vec<Vec<(Chord, Scope)>> = self.menus.commands.iter().map(|c| c.binds.clone()).collect();
        let listed: std::collections::BTreeSet<usize> = given.iter().map(|g| g.0).collect();
        for &ci in &listed {
            table[ci].retain(|(_, s)| !named(s));
        }
        for (ci, scope, line, chords) in &given {
            for c in chords {
                for (oi, other) in table.iter().enumerate() {
                    if let Some((k, _)) = other.iter().find(|(k, s)| s == scope && k.collides(c)) {
                        let who = self.command_label(CommandId(oi as u32 + 1));
                        return Err(fail(*line, format!("{c} collides with {k} of {who} in that scope")));
                    }
                }
                table[*ci].push((*c, *scope));
            }
            if table[*ci].len() > MAX_BINDINGS {
                return Err(fail(*line, format!("a command has at most {MAX_BINDINGS} shortcuts")));
            }
        }
        for (c, binds) in self.menus.commands.iter_mut().zip(table) {
            c.binds = binds;
        }
        self.draw_dirty = true;
        Ok(())
    }

    /// The scopes that hold keys now, innermost first (`Global` last, or left out inside a modal dialog).
    fn active_scopes(&self) -> Vec<Scope> {
        let mut out = Vec::new();
        let modal = self.modal_top();
        if let Some(f) = self.focus {
            for w in self.up_from(f) {
                out.push(Scope::Widget(w));
                if Some(w) == modal {
                    return out;
                }
            }
        }
        if modal.is_none() {
            out.push(Scope::Global);
        } else if let Some(m) = modal {
            out.push(Scope::Widget(m));
        }
        out
    }

    /// The command a key press would run now, if any (enabled or not), with its scope's depth.
    pub(super) fn shortcut_for(&self, code: i32, mods: Mods) -> Option<CommandId> {
        let platform = self.menus.platform;
        let scopes = self.active_scopes();
        let mut best: Option<(usize, CommandId)> = None;
        for (i, c) in self.menus.commands.iter().enumerate() {
            for (k, s) in &c.binds {
                if k.resolve(platform) != (code, mods) {
                    continue;
                }
                if let Some(depth) = scopes.iter().position(|x| x == s) {
                    if best.is_none_or(|(d, _)| depth < d) {
                        best = Some((depth, CommandId(i as u32 + 1)));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    /// A key went down: run the shortcut bound to it, unless a focused text editor keeps the key. Whether one ran.
    pub(super) fn shortcut_key(&mut self, code: i32, mods: Mods) -> bool {
        if !Mods::of_key(code).is_empty() {
            return false;
        }
        let Some(cmd) = self.shortcut_for(code, mods) else { return false };
        if !self.command_enabled(cmd).unwrap_or(false) {
            return false;
        }
        let editing =
            self.focus.is_some_and(|f| matches!(self.kind(f), Some(WidgetKind::TextInput | WidgetKind::TextArea)));
        if editing && text_takes(code, mods, self.menus.platform) {
            return false;
        }
        // A focused list, tree, table or grid takes printable keys (codes 32 to 126) for type-ahead find (0.34).
        let finding = self.focus.is_some_and(|f| self.kind(f).is_some_and(WidgetKind::is_view));
        let plain = !(mods.contains(Mods::CTRL) || mods.contains(Mods::SUPER) || mods.contains(Mods::ALT));
        if finding && plain && (32..=126).contains(&code) {
            return false;
        }
        let widget = self.focus.unwrap_or(ROOT);
        self.invoke(cmd);
        self.push_event(UiEvent { widget, kind: UiEventKind::Command { command: cmd } });
        true
    }
}

fn check_count(n: usize) -> Result<(), UiError> {
    if n >= MAX_BINDINGS {
        return Err(UiError::InvalidValue("a command has at most 32 shortcuts"));
    }
    Ok(())
}
