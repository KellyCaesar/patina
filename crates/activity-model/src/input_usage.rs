//! Pure keyboard input statistics rules.
//!
//! Privacy boundary: this module only knows key codes, counts and integers.
//! It never receives text, input order or clipboard content. Platform code
//! passes raw key events in; storage receives aggregate rows out.

/// Windows Raw Input keyboard flag: the key was released.
pub const RAW_KEY_BREAK: u16 = 1;
/// Windows Raw Input keyboard flag: the key carries the extended `E0` prefix.
pub const RAW_KEY_E0: u16 = 2;
/// Windows Raw Input keyboard flag: the key carries the `E1` prefix.
pub const RAW_KEY_E1: u16 = 4;

const VK_BACK: u8 = 0x08;
const VK_TAB: u8 = 0x09;
const VK_RETURN: u8 = 0x0D;
const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_ESCAPE: u8 = 0x1B;
const VK_LWIN: u8 = 0x5B;
const VK_RWIN: u8 = 0x5C;
const VK_F4: u8 = 0x73;
const VK_LSHIFT: u8 = 0xA0;
const VK_RSHIFT: u8 = 0xA1;
const VK_LCONTROL: u8 = 0xA2;
const VK_RCONTROL: u8 = 0xA3;
const VK_LMENU: u8 = 0xA4;
const VK_RMENU: u8 = 0xA5;
const VK_OEM_PERIOD: u8 = 0xBE;
const SCAN_RSHIFT: u16 = 0x36;

pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
pub const MOD_WIN: u8 = 8;

/// Normalize a Raw Input virtual key so left/right modifiers stay distinct
/// and NumLock-induced fake Shift events are dropped.
pub fn normalize_virtual_key(vkey: u16, make_code: u16, flags: u16) -> Option<u8> {
    if vkey == 0 || vkey >= 0xFF {
        return None;
    }
    let e0 = flags & RAW_KEY_E0 != 0;
    let e1 = flags & RAW_KEY_E1 != 0;
    Some(match vkey {
        VK_SHIFT if e0 => return None,
        VK_SHIFT if make_code == SCAN_RSHIFT => VK_RSHIFT,
        VK_SHIFT => VK_LSHIFT,
        VK_CONTROL if e1 => return None,
        VK_CONTROL if e0 => VK_RCONTROL,
        VK_CONTROL => VK_LCONTROL,
        VK_MENU if e0 => VK_RMENU,
        VK_MENU => VK_LMENU,
        v => v as u8,
    })
}

pub fn is_modifier(vk: u8) -> bool {
    matches!(
        vk,
        VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN
    )
}

/// One whitelisted shortcut. Only exact modifier combinations match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub modifiers: u8,
    pub vk: u8,
    pub name: &'static str,
}

const fn shortcut(modifiers: u8, vk: u8, name: &'static str) -> Shortcut {
    Shortcut {
        modifiers,
        vk,
        name,
    }
}

const CTRL: u8 = MOD_CTRL;
const CTRL_SHIFT: u8 = MOD_CTRL | MOD_SHIFT;

/// Stable order of shortcut statistics. Names are persisted in
/// `shortcut_usage.combo`, so existing entries must not be renamed.
pub const SHORTCUTS: [Shortcut; 28] = [
    shortcut(CTRL, b'C', "Ctrl+C"),
    shortcut(CTRL, b'V', "Ctrl+V"),
    shortcut(CTRL, b'X', "Ctrl+X"),
    shortcut(CTRL, b'Z', "Ctrl+Z"),
    shortcut(CTRL, b'Y', "Ctrl+Y"),
    shortcut(CTRL, b'S', "Ctrl+S"),
    shortcut(CTRL, b'A', "Ctrl+A"),
    shortcut(CTRL, b'F', "Ctrl+F"),
    shortcut(CTRL, b'T', "Ctrl+T"),
    shortcut(CTRL, b'W', "Ctrl+W"),
    shortcut(CTRL, b'N', "Ctrl+N"),
    shortcut(CTRL, b'P', "Ctrl+P"),
    shortcut(CTRL, b'R', "Ctrl+R"),
    shortcut(CTRL, VK_TAB, "Ctrl+Tab"),
    shortcut(CTRL_SHIFT, b'T', "Ctrl+Shift+T"),
    shortcut(CTRL_SHIFT, b'Z', "Ctrl+Shift+Z"),
    shortcut(CTRL_SHIFT, VK_ESCAPE, "Ctrl+Shift+Esc"),
    shortcut(MOD_ALT, VK_TAB, "Alt+Tab"),
    shortcut(MOD_ALT, VK_F4, "Alt+F4"),
    shortcut(MOD_WIN, b'D', "Win+D"),
    shortcut(MOD_WIN, b'E', "Win+E"),
    shortcut(MOD_WIN, b'L', "Win+L"),
    shortcut(MOD_WIN, b'V', "Win+V"),
    shortcut(MOD_WIN, b'R', "Win+R"),
    shortcut(MOD_WIN, b'I', "Win+I"),
    shortcut(MOD_WIN, VK_TAB, "Win+Tab"),
    shortcut(MOD_WIN | MOD_SHIFT, b'S', "Win+Shift+S"),
    shortcut(MOD_WIN, VK_OEM_PERIOD, "Win+."),
];

pub const SHORTCUT_COUNT: usize = SHORTCUTS.len();

/// Index into [`SHORTCUTS`] for a press with the given modifiers, or `None`
/// when the combinations are not whitelisted.
pub fn match_shortcut(modifiers: u8, vk: u8) -> Option<usize> {
    if modifiers == 0 {
        return None;
    }
    SHORTCUTS
        .iter()
        .position(|entry| entry.modifiers == modifiers && entry.vk == vk)
}

pub fn shortcut_name(index: usize) -> Option<&'static str> {
    SHORTCUTS.get(index).map(|entry| entry.name)
}

/// 256-bit key-down state used to filter auto-repeat presses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyState {
    down: [u64; 4],
}

impl KeyState {
    /// Records a press. Returns `true` only for a down transition, so holding
    /// a key never counts repeated key-down events.
    pub fn press(&mut self, vk: u8) -> bool {
        let (word, bit) = (usize::from(vk) / 64, 1u64 << (vk % 64));
        let first = self.down[word] & bit == 0;
        self.down[word] |= bit;
        first
    }

    pub fn release(&mut self, vk: u8) {
        self.down[usize::from(vk) / 64] &= !(1u64 << (vk % 64));
    }

    pub fn is_down(&self, vk: u8) -> bool {
        self.down[usize::from(vk) / 64] & (1u64 << (vk % 64)) != 0
    }

    pub fn any_down(&self) -> bool {
        self.down.iter().any(|word| *word != 0)
    }

    pub fn modifiers(&self) -> u8 {
        let mut modifiers = 0;
        if self.is_down(VK_LCONTROL) || self.is_down(VK_RCONTROL) {
            modifiers |= MOD_CTRL;
        }
        if self.is_down(VK_LSHIFT) || self.is_down(VK_RSHIFT) {
            modifiers |= MOD_SHIFT;
        }
        if self.is_down(VK_LMENU) || self.is_down(VK_RMENU) {
            modifiers |= MOD_ALT;
        }
        if self.is_down(VK_LWIN) || self.is_down(VK_RWIN) {
            modifiers |= MOD_WIN;
        }
        modifiers
    }

    /// Clears every held key, for example when tracking pauses, locks or sleeps
    /// so a stale modifier cannot leak into the next press.
    pub fn clear(&mut self) {
        self.down = [0; 4];
    }
}

/// Outcome of one raw keyboard event after repeat filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPress {
    /// Release, invalid code or an auto-repeat press. Nothing to count.
    Ignored,
    /// A new key-down transition.
    Press { vk: u8 },
}

/// Keyboard state machine shared by platform sampling and tests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyboardTracker {
    keys: KeyState,
}

impl KeyboardTracker {
    pub fn handle_raw(&mut self, vkey: u16, make_code: u16, flags: u16) -> KeyPress {
        let Some(vk) = normalize_virtual_key(vkey, make_code, flags) else {
            return KeyPress::Ignored;
        };
        if flags & RAW_KEY_BREAK != 0 {
            self.keys.release(vk);
            return KeyPress::Ignored;
        }
        if !self.keys.press(vk) {
            return KeyPress::Ignored;
        }
        KeyPress::Press { vk }
    }

    /// Shortcut hit for a pressed key, evaluated against currently held
    /// modifiers. Modifiers themselves never form a shortcut.
    pub fn shortcut_for(&self, vk: u8) -> Option<usize> {
        if is_modifier(vk) {
            return None;
        }
        match_shortcut(self.keys.modifiers(), vk)
    }

    pub fn keys(&self) -> &KeyState {
        &self.keys
    }

    pub fn release(&mut self, vk: u8) {
        self.keys.release(vk);
    }

    /// Forget every held key without emitting counts.
    pub fn reset(&mut self) {
        self.keys.clear();
    }
}

/// Keyboard and mouse totals for one minute and application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputCounts {
    pub keys: i64,
    pub left_clicks: i64,
    pub right_clicks: i64,
    pub middle_clicks: i64,
    pub scroll_ticks: i64,
    pub mouse_distance_mm: i64,
}

impl InputCounts {
    pub fn is_zero(&self) -> bool {
        self.keys == 0
            && self.left_clicks == 0
            && self.right_clicks == 0
            && self.middle_clicks == 0
            && self.scroll_ticks == 0
            && self.mouse_distance_mm == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputUsageRow {
    pub minute_start_ms: i64,
    pub exe_name: String,
    pub counts: InputCounts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyUsageRow {
    pub hour_start_ms: i64,
    pub virtual_key: u8,
    pub count: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutUsageRow {
    pub day_key: String,
    pub combo: &'static str,
    pub count: i64,
}

/// Rows completed since the previous flush. Callers accumulate into one
/// buffer per commit batch and clear it after a successful write.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputFlush {
    pub usage: Vec<InputUsageRow>,
    pub keys: Vec<KeyUsageRow>,
    pub shortcuts: Vec<ShortcutUsageRow>,
}

#[derive(Debug)]
struct UsageBucket {
    minute_start_ms: i64,
    exe_name: String,
    counts: InputCounts,
}

#[derive(Debug)]
struct KeyBucket {
    hour_start_ms: i64,
    counts: [u32; 256],
}

#[derive(Debug)]
struct ShortcutBucket {
    day_key: String,
    counts: [u32; SHORTCUT_COUNT],
}

/// In-memory aggregation for input counts before batch persistence.
#[derive(Debug, Default)]
pub struct InputAggregator {
    usage: Option<UsageBucket>,
    key_bucket: Option<KeyBucket>,
    shortcut_bucket: Option<ShortcutBucket>,
    mm_carry: f64,
}

impl InputAggregator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one counted key press. `exe_name` is `None` whenever tracing,
    /// exclusion, anonymity or lock state makes the foreground ineligible.
    pub fn record_key(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        vk: u8,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        let Some(exe_name) = exe_name.filter(|_| flags.totals) else {
            return;
        };
        self.usage_bucket(now_ms, exe_name, out).counts.keys += 1;
        if flags.keys {
            let hour = hour_floor(now_ms);
            if self
                .key_bucket
                .as_ref()
                .is_some_and(|bucket| bucket.hour_start_ms != hour)
            {
                self.roll_keys(out);
            }
            let bucket = self.key_bucket.get_or_insert_with(|| KeyBucket {
                hour_start_ms: hour,
                counts: [0; 256],
            });
            bucket.counts[usize::from(vk)] += 1;
        }
    }

    /// Record one whitelisted shortcut press. `day_key` is the logical day the
    /// press belongs to, computed by the caller's day-boundary rules.
    pub fn record_shortcut(
        &mut self,
        exe_name: Option<&str>,
        day_key: &str,
        shortcut: usize,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        if !flags.shortcuts || exe_name.is_none() || shortcut >= SHORTCUT_COUNT {
            return;
        }
        if self
            .shortcut_bucket
            .as_ref()
            .is_some_and(|bucket| bucket.day_key != day_key)
        {
            self.roll_shortcuts(out);
        }
        let bucket = self.shortcut_bucket.get_or_insert_with(|| ShortcutBucket {
            day_key: day_key.to_owned(),
            counts: [0; SHORTCUT_COUNT],
        });
        bucket.counts[shortcut] += 1;
    }

    /// Record one mouse button press.
    pub fn record_click(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        button: MouseButton,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        let Some(exe_name) = exe_name.filter(|_| flags.totals) else {
            return;
        };
        let counts = &mut self.usage_bucket(now_ms, exe_name, out).counts;
        match button {
            MouseButton::Left => counts.left_clicks += 1,
            MouseButton::Right => counts.right_clicks += 1,
            MouseButton::Middle => counts.middle_clicks += 1,
        }
    }

    /// Record vertical wheel ticks already converted from raw wheel deltas.
    pub fn record_scroll(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        ticks: i64,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        if ticks <= 0 {
            return;
        }
        let Some(exe_name) = exe_name.filter(|_| flags.totals) else {
            return;
        };
        self.usage_bucket(now_ms, exe_name, out).counts.scroll_ticks += ticks;
    }

    /// Record pointer travel in millimetres. Sub-millimetre remainders carry
    /// across calls and buckets so rounding does not systematically lose distance.
    pub fn record_pointer_distance(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        millimetres: f64,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        if !millimetres.is_finite() || millimetres <= 0.0 {
            return;
        }
        let Some(exe_name) = exe_name.filter(|_| flags.totals) else {
            return;
        };
        let total = self.mm_carry + millimetres;
        let whole = total.floor();
        self.mm_carry = total - whole;
        if whole >= 1.0 {
            self.usage_bucket(now_ms, exe_name, out)
                .counts
                .mouse_distance_mm += whole as i64;
        }
    }

    /// Emit every open bucket. Called on periodic commits, pause, lock, exit
    /// and before privacy switches or exclusions change.
    pub fn flush(&mut self, out: &mut InputFlush) {
        self.roll_usage(out);
        self.roll_keys(out);
        self.roll_shortcuts(out);
    }

    fn usage_bucket<'a>(
        &'a mut self,
        now_ms: i64,
        exe_name: &str,
        out: &mut InputFlush,
    ) -> &'a mut UsageBucket {
        let minute = minute_floor(now_ms);
        if !self
            .usage
            .as_ref()
            .is_some_and(|bucket| bucket.minute_start_ms == minute && bucket.exe_name == exe_name)
        {
            self.roll_usage(out);
        }
        self.usage.get_or_insert_with(|| UsageBucket {
            minute_start_ms: minute,
            exe_name: exe_name.to_owned(),
            counts: InputCounts::default(),
        })
    }

    fn roll_usage(&mut self, out: &mut InputFlush) {
        if let Some(bucket) = self.usage.take() {
            if !bucket.counts.is_zero() {
                out.usage.push(InputUsageRow {
                    minute_start_ms: bucket.minute_start_ms,
                    exe_name: bucket.exe_name,
                    counts: bucket.counts,
                });
            }
        }
    }

    fn roll_keys(&mut self, out: &mut InputFlush) {
        if let Some(bucket) = self.key_bucket.take() {
            for (vk, count) in bucket.counts.into_iter().enumerate() {
                if count > 0 {
                    out.keys.push(KeyUsageRow {
                        hour_start_ms: bucket.hour_start_ms,
                        virtual_key: vk as u8,
                        count: i64::from(count),
                    });
                }
            }
        }
    }

    fn roll_shortcuts(&mut self, out: &mut InputFlush) {
        if let Some(bucket) = self.shortcut_bucket.take() {
            for (index, count) in bucket.counts.into_iter().enumerate() {
                if count > 0 {
                    out.shortcuts.push(ShortcutUsageRow {
                        day_key: bucket.day_key.clone(),
                        combo: SHORTCUTS[index].name,
                        count: i64::from(count),
                    });
                }
            }
        }
    }
}

/// Stateful input session that ties raw device events to aggregate rows.
///
/// Platform code feeds raw codes exactly as Windows reports them and supplies
/// the eligible foreground executable, logical day key and effective flags.
/// When tracing pauses, locks or the foreground becomes ineligible, call
/// [`InputSession::flush`] then [`InputSession::reset`]; no count is assigned
/// to the ineligible interval.
#[derive(Debug, Default)]
pub struct InputSession {
    keyboard: KeyboardTracker,
    wheel: WheelAccumulator,
    pointer: PointerMotion,
    aggregator: InputAggregator,
}

impl InputSession {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_key_raw(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        day_key: &str,
        flags: crate::settings::InputCollectionFlags,
        vkey: u16,
        make_code: u16,
        raw_flags: u16,
        out: &mut InputFlush,
    ) {
        let KeyPress::Press { vk } = self.keyboard.handle_raw(vkey, make_code, raw_flags) else {
            return;
        };
        let shortcut = self.keyboard.shortcut_for(vk);
        self.aggregator.record_key(now_ms, exe_name, vk, flags, out);
        if let Some(index) = shortcut {
            self.aggregator
                .record_shortcut(exe_name, day_key, index, flags, out);
        }
    }

    pub fn handle_button(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        button: MouseButton,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        self.aggregator
            .record_click(now_ms, exe_name, button, flags, out);
    }

    /// `delta` is the signed raw wheel delta; magnitude is counted in notches.
    pub fn handle_wheel(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        delta: i32,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        let ticks = self.wheel.push(delta);
        if ticks > 0 {
            self.aggregator
                .record_scroll(now_ms, exe_name, ticks, flags, out);
        }
    }

    /// Feed a cursor sample with the effective DPI of the monitor under it.
    pub fn handle_pointer(
        &mut self,
        now_ms: i64,
        exe_name: Option<&str>,
        x: i32,
        y: i32,
        dpi: f64,
        flags: crate::settings::InputCollectionFlags,
        out: &mut InputFlush,
    ) {
        let millimetres = self.pointer.observe(x, y, dpi);
        if millimetres > 0 {
            self.aggregator.record_pointer_distance(
                now_ms,
                exe_name,
                millimetres as f64,
                flags,
                out,
            );
        }
    }

    pub fn flush(&mut self, out: &mut InputFlush) {
        self.aggregator.flush(out);
    }

    /// Forget held keys, partial wheel notches and the cursor reference point.
    pub fn reset(&mut self) {
        self.keyboard.reset();
        self.wheel.reset();
        self.pointer.reset();
    }

    /// Drop only the cursor reference after a failed sample or display change.
    pub fn reset_cursor(&mut self) {
        self.pointer.reset();
    }

    pub fn keyboard(&self) -> &KeyboardTracker {
        &self.keyboard
    }
}

/// Effective collection switches after session state is applied.
pub fn effective_flags(
    settings: &crate::settings::ExtensionSettings,
    paused: bool,
    locked: bool,
    suspended: bool,
) -> crate::settings::InputCollectionFlags {
    if paused || locked || suspended {
        crate::settings::InputCollectionFlags::NONE
    } else {
        settings.effective_input()
    }
}

/// Local calendar day key for shortcut counts at the default midnight boundary.
pub fn local_day_key(now_ms: i64) -> String {
    local_day_key_at(now_ms, crate::day_boundary::DayBoundary::default())
}

/// Logical day key using the configured statistics day boundary.
pub fn local_day_key_at(now_ms: i64, boundary: crate::day_boundary::DayBoundary) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map(|timestamp| {
            boundary
                .logical_day(timestamp.date_naive(), timestamp.time())
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default()
}

pub fn minute_floor(now_ms: i64) -> i64 {
    now_ms.div_euclid(60_000) * 60_000
}

pub fn hour_floor(now_ms: i64) -> i64 {
    now_ms.div_euclid(3_600_000) * 3_600_000
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// One Windows wheel notch. Raw deltas are summed as absolute values and only
/// whole notches become statistics; the remainder stays in memory.
pub const WHEEL_DELTA: i32 = 120;

/// Raw pointer events that jump further than this in one sample are treated as
/// cursor warps (for example a program moving the pointer) and add no distance.
pub const MAX_POINTER_JUMP_PX: f64 = 1500.0;
const MILLIMETRES_PER_INCH: f64 = 25.4;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WheelAccumulator {
    remainder: i32,
}

impl WheelAccumulator {
    /// Feed an unsigned wheel delta magnitude. Returns completed notches.
    pub fn push(&mut self, delta: i32) -> i64 {
        self.remainder = self.remainder.saturating_add(delta.abs());
        let ticks = self.remainder / WHEEL_DELTA;
        self.remainder %= WHEEL_DELTA;
        i64::from(ticks)
    }

    pub fn pending(&self) -> i32 {
        self.remainder
    }

    pub fn reset(&mut self) {
        self.remainder = 0;
    }
}

/// Converts successive cursor positions into whole millimetres using the
/// effective DPI of the monitor under the pointer.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PointerMotion {
    last: Option<(i32, i32)>,
    pending_mm: f64,
}

impl PointerMotion {
    pub fn observe(&mut self, x: i32, y: i32, dpi: f64) -> i64 {
        let Some((last_x, last_y)) = self.last.replace((x, y)) else {
            return 0;
        };
        if !dpi.is_finite() || dpi <= 0.0 {
            return 0;
        }
        let dx = f64::from(x) - f64::from(last_x);
        let dy = f64::from(y) - f64::from(last_y);
        let pixels = (dx * dx + dy * dy).sqrt();
        if pixels <= 0.0 || pixels >= MAX_POINTER_JUMP_PX {
            return 0;
        }
        let total = self.pending_mm + pixels / dpi * MILLIMETRES_PER_INCH;
        let whole = total.floor();
        self.pending_mm = total - whole;
        whole as i64
    }

    pub fn pending_mm(&self) -> f64 {
        self.pending_mm
    }

    /// Drops the reference point and fractional remainder after lock, sleep,
    /// pause or a monitor layout change.
    pub fn reset(&mut self) {
        self.last = None;
        self.pending_mm = 0.0;
    }
}

/// Display label for a virtual key, used by reports and keyboard heatmaps.
/// Returns `None` for keys without a stable printable name.
pub fn virtual_key_name(vk: u8) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    const FUNCTION_KEYS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    Some(match vk {
        0x41..=0x5A => LETTERS[usize::from(vk - 0x41)],
        0x30..=0x39 => DIGITS[usize::from(vk - 0x30)],
        0x60..=0x69 => DIGITS[usize::from(vk - 0x60)],
        0x70..=0x7B => FUNCTION_KEYS[usize::from(vk - 0x70)],
        VK_BACK => "Backspace",
        VK_TAB => "Tab",
        VK_RETURN => "Enter",
        0x10 | VK_LSHIFT | VK_RSHIFT => "Shift",
        0x11 | VK_LCONTROL | VK_RCONTROL => "Ctrl",
        0x12 | VK_LMENU | VK_RMENU => "Alt",
        0x14 => "Caps Lock",
        VK_ESCAPE => "Esc",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        VK_OEM_PERIOD => ".",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::InputCollectionFlags;

    const TOTALS_ONLY: InputCollectionFlags = InputCollectionFlags {
        totals: true,
        keys: false,
        shortcuts: false,
    };
    const TOTALS_AND_KEYS: InputCollectionFlags = InputCollectionFlags {
        totals: true,
        keys: true,
        shortcuts: false,
    };

    #[test]
    fn auto_repeat_is_not_a_new_press() {
        let mut tracker = KeyboardTracker::default();
        assert_eq!(
            tracker.handle_raw(0x41, 0x1E, 0),
            KeyPress::Press { vk: 0x41 }
        );
        assert_eq!(tracker.handle_raw(0x41, 0x1E, 0), KeyPress::Ignored);
        assert_eq!(tracker.handle_raw(0x41, 0x1E, 0), KeyPress::Ignored);
        tracker.handle_raw(0x41, 0x1E, RAW_KEY_BREAK);
        assert_eq!(
            tracker.handle_raw(0x41, 0x1E, 0),
            KeyPress::Press { vk: 0x41 }
        );
        assert!(tracker.keys().is_down(0x41));
        tracker.reset();
        assert!(!tracker.keys().any_down());
    }

    #[test]
    fn left_and_right_modifiers_normalize_and_invalid_events_are_dropped() {
        assert_eq!(normalize_virtual_key(0x10, 0x2A, 0), Some(VK_LSHIFT));
        assert_eq!(normalize_virtual_key(0x10, 0x36, 0), Some(VK_RSHIFT));
        assert_eq!(normalize_virtual_key(0x10, 0x2A, RAW_KEY_E0), None);
        assert_eq!(normalize_virtual_key(0x11, 0x1D, 0), Some(VK_LCONTROL));
        assert_eq!(
            normalize_virtual_key(0x11, 0x1D, RAW_KEY_E0),
            Some(VK_RCONTROL)
        );
        assert_eq!(normalize_virtual_key(0x11, 0x1D, RAW_KEY_E1), None);
        assert_eq!(
            normalize_virtual_key(0x12, 0x38, RAW_KEY_E0),
            Some(VK_RMENU)
        );
        assert_eq!(normalize_virtual_key(0x41, 0x1E, 0), Some(0x41));
        assert_eq!(normalize_virtual_key(0, 0, 0), None);
        assert_eq!(normalize_virtual_key(0xFF, 0, 0), None);
        assert_eq!(
            KeyboardTracker::default().handle_raw(0, 0, 0),
            KeyPress::Ignored
        );
        assert!(is_modifier(VK_LWIN) && is_modifier(VK_RCONTROL));
        assert!(!is_modifier(0x41));
    }

    #[test]
    fn modifiers_reflect_held_state_and_reset_clears_them() {
        let mut tracker = KeyboardTracker::default();
        tracker.handle_raw(0xA2, 0x1D, 0);
        tracker.handle_raw(0xA2, 0x1D, 0);
        tracker.handle_raw(0xA0, 0x2A, 0);
        assert_eq!(tracker.keys().modifiers(), MOD_CTRL | MOD_SHIFT);
        tracker.handle_raw(0xA2, 0x1D, RAW_KEY_BREAK);
        assert_eq!(tracker.keys().modifiers(), MOD_SHIFT);
        tracker.reset();
        assert_eq!(tracker.keys().modifiers(), 0);
    }

    #[test]
    fn aggregator_splits_minute_and_application_buckets_and_keeps_hourly_keys() {
        let base = 1_800_000_000_000i64; // whole minute
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_key(
            base + 1_000,
            Some("editor.exe"),
            b'A',
            TOTALS_AND_KEYS,
            &mut out,
        );
        aggregator.record_key(
            base + 5_000,
            Some("editor.exe"),
            b'A',
            TOTALS_AND_KEYS,
            &mut out,
        );
        aggregator.record_key(
            base + 9_000,
            Some("browser.exe"),
            b'B',
            TOTALS_AND_KEYS,
            &mut out,
        );
        aggregator.record_key(
            base + 61_000,
            Some("browser.exe"),
            b'B',
            TOTALS_AND_KEYS,
            &mut out,
        );
        assert_eq!(out.usage.len(), 2);
        aggregator.flush(&mut out);

        let editor: i64 = out
            .usage
            .iter()
            .filter(|row| row.exe_name == "editor.exe")
            .map(|row| row.counts.keys)
            .sum();
        let browser: i64 = out
            .usage
            .iter()
            .filter(|row| row.exe_name == "browser.exe")
            .map(|row| row.counts.keys)
            .sum();
        assert_eq!(editor, 2);
        assert_eq!(browser, 2);
        assert_eq!(
            out.usage
                .iter()
                .find(|row| row.exe_name == "editor.exe")
                .unwrap()
                .minute_start_ms,
            base
        );
        let next_minute_browser = out
            .usage
            .iter()
            .find(|row| row.exe_name == "browser.exe" && row.minute_start_ms == base + 60_000)
            .expect("browser bucket in the next minute");
        assert_eq!(next_minute_browser.counts.keys, 1);

        let key_a: i64 = out
            .keys
            .iter()
            .filter(|row| row.virtual_key == b'A')
            .map(|row| row.count)
            .sum();
        let key_b: i64 = out
            .keys
            .iter()
            .filter(|row| row.virtual_key == b'B')
            .map(|row| row.count)
            .sum();
        assert_eq!((key_a, key_b), (2, 2));
        assert!(out
            .keys
            .iter()
            .all(|row| row.hour_start_ms == hour_floor(base)));
    }

    #[test]
    fn hourly_keys_roll_over_and_only_emit_non_zero_keys() {
        let hour = hour_floor(1_800_000_000_000i64);
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_key(
            hour + 10_000,
            Some("editor.exe"),
            b'X',
            TOTALS_AND_KEYS,
            &mut out,
        );
        aggregator.record_key(
            hour + 3_600_000 + 1_000,
            Some("editor.exe"),
            b'X',
            TOTALS_AND_KEYS,
            &mut out,
        );
        assert_eq!(out.keys.len(), 1);
        assert_eq!(out.keys[0].hour_start_ms, hour);
        assert_eq!(out.keys[0].virtual_key, b'X');
        aggregator.flush(&mut out);
        assert_eq!(
            out.keys
                .iter()
                .map(|row| (row.hour_start_ms, row.count))
                .collect::<Vec<_>>(),
            vec![(hour, 1), (hour + 3_600_000, 1)]
        );
    }

    #[test]
    fn privacy_flags_and_ineligible_foreground_suppress_collection() {
        let base = 1_800_000_000_000i64;
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_key(base, None, b'A', TOTALS_AND_KEYS, &mut out);
        aggregator.record_key(
            base,
            Some("editor.exe"),
            b'A',
            InputCollectionFlags::NONE,
            &mut out,
        );
        aggregator.record_key(base, Some("editor.exe"), b'A', TOTALS_ONLY, &mut out);
        aggregator.flush(&mut out);
        assert_eq!(out.usage.len(), 1);
        assert_eq!(out.usage[0].counts.keys, 1);
        assert!(out.keys.is_empty());
    }

    #[test]
    fn flush_twice_does_not_duplicate_rows() {
        let base = 1_800_000_000_000i64;
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_key(base, Some("editor.exe"), b'Q', TOTALS_AND_KEYS, &mut out);
        aggregator.flush(&mut out);
        let first = out.clone();
        aggregator.flush(&mut out);
        assert_eq!(out, first);
        assert_eq!(first.usage.len(), 1);
        assert_eq!(first.keys.len(), 1);
    }

    #[test]
    fn virtual_key_names_cover_common_keys() {
        assert_eq!(virtual_key_name(b'A'), Some("A"));
        assert_eq!(virtual_key_name(b'7'), Some("7"));
        assert_eq!(virtual_key_name(0x7B), Some("F12"));
        assert_eq!(virtual_key_name(VK_TAB), Some("Tab"));
        assert_eq!(virtual_key_name(0xFE), None);
    }

    #[test]
    fn wheel_accumulates_partial_notches_and_survives_reset() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.push(60), 0);
        assert_eq!(wheel.push(60), 1);
        assert_eq!(wheel.push(240), 2);
        assert_eq!(wheel.push(-119), 0);
        assert_eq!(wheel.pending(), 119);
        assert_eq!(wheel.push(1), 1);
        assert_eq!(wheel.pending(), 0);
        wheel.push(60);
        wheel.reset();
        assert_eq!(wheel.pending(), 0);
    }

    #[test]
    fn pointer_motion_converts_dpi_distance_and_skips_jumps() {
        let mut motion = PointerMotion::default();
        assert_eq!(motion.observe(100, 100, 96.0), 0);
        // 96 px at 96 DPI is 25.4 mm; whole millimetres emit, fractions carry.
        assert_eq!(motion.observe(196, 100, 96.0), 25);
        assert_eq!(motion.observe(292, 100, 96.0), 25);
        assert_eq!(motion.observe(388, 100, 96.0), 26);
        assert!((motion.pending_mm() - 0.2).abs() < 1e-9);

        // A warp updates the reference point but contributes no distance.
        assert_eq!(motion.observe(3000, 100, 96.0), 0);
        assert_eq!(motion.observe(3010, 100, 96.0), 2);
        // Invalid DPI is ignored and keeps the last point.
        assert_eq!(motion.observe(3020, 100, 0.0), 0);
        assert_eq!(motion.observe(3020, 100, 96.0), 0);
        motion.reset();
        assert_eq!(motion.observe(3020, 100, 96.0), 0);
        assert_eq!(motion.observe(3020, 100, 96.0), 0);
    }

    #[test]
    fn aggregator_records_mouse_clicks_scroll_and_carried_distance() {
        let base = 1_800_000_000_000i64;
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_click(
            base,
            Some("editor.exe"),
            MouseButton::Left,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_click(
            base + 1,
            Some("editor.exe"),
            MouseButton::Left,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_click(
            base + 2,
            Some("editor.exe"),
            MouseButton::Right,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_click(
            base + 3,
            Some("editor.exe"),
            MouseButton::Middle,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_scroll(base + 4, Some("editor.exe"), 3, TOTALS_ONLY, &mut out);
        aggregator.record_scroll(base + 5, Some("editor.exe"), 0, TOTALS_ONLY, &mut out);
        aggregator.record_scroll(base + 6, Some("editor.exe"), -2, TOTALS_ONLY, &mut out);
        aggregator.record_pointer_distance(
            base + 7,
            Some("editor.exe"),
            0.6,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_pointer_distance(
            base + 8,
            Some("editor.exe"),
            0.6,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_pointer_distance(
            base + 9,
            Some("editor.exe"),
            f64::NAN,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.flush(&mut out);

        assert_eq!(out.usage.len(), 1);
        let counts = out.usage[0].counts;
        assert_eq!(counts.left_clicks, 2);
        assert_eq!(counts.right_clicks, 1);
        assert_eq!(counts.middle_clicks, 1);
        assert_eq!(counts.scroll_ticks, 3);
        assert_eq!(counts.mouse_distance_mm, 1);
        assert_eq!(counts.keys, 0);
    }

    #[test]
    fn mouse_distance_remainder_carries_across_minute_and_app_changes() {
        let base = 1_800_000_000_000i64;
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_pointer_distance(
            base + 50_000,
            Some("editor.exe"),
            0.4,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_pointer_distance(
            base + 61_000,
            Some("browser.exe"),
            0.4,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.record_pointer_distance(
            base + 62_000,
            Some("browser.exe"),
            0.4,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.flush(&mut out);
        assert_eq!(out.usage.len(), 1);
        assert_eq!(out.usage[0].exe_name, "browser.exe");
        assert_eq!(out.usage[0].minute_start_ms, base + 60_000);
        assert_eq!(out.usage[0].counts.mouse_distance_mm, 1);
    }

    #[test]
    fn mouse_events_respect_privacy_flags_and_foreground_eligibility() {
        let base = 1_800_000_000_000i64;
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        aggregator.record_click(base, None, MouseButton::Left, TOTALS_ONLY, &mut out);
        aggregator.record_scroll(
            base,
            Some("editor.exe"),
            2,
            InputCollectionFlags::NONE,
            &mut out,
        );
        aggregator.record_pointer_distance(base, None, 40.0, TOTALS_ONLY, &mut out);
        aggregator.record_click(
            base,
            Some("editor.exe"),
            MouseButton::Left,
            TOTALS_ONLY,
            &mut out,
        );
        aggregator.flush(&mut out);
        assert_eq!(out.usage.len(), 1);
        assert_eq!(out.usage[0].counts.left_clicks, 1);
        assert_eq!(out.usage[0].counts.scroll_ticks, 0);
        assert_eq!(out.usage[0].counts.mouse_distance_mm, 0);
    }

    #[test]
    fn shortcuts_require_exact_modifiers_and_unique_names() {
        assert_eq!(match_shortcut(0, b'C'), None);
        assert_eq!(
            match_shortcut(MOD_CTRL, b'C').map(|index| SHORTCUTS[index].name),
            Some("Ctrl+C")
        );
        assert_eq!(match_shortcut(MOD_CTRL | MOD_SHIFT, b'C'), None);
        assert_eq!(
            match_shortcut(MOD_CTRL | MOD_SHIFT, VK_ESCAPE).map(|index| SHORTCUTS[index].name),
            Some("Ctrl+Shift+Esc")
        );
        assert_eq!(
            match_shortcut(MOD_WIN, VK_OEM_PERIOD).map(|index| SHORTCUTS[index].name),
            Some("Win+.")
        );
        assert_eq!(shortcut_name(SHORTCUT_COUNT), None);
        for (index, entry) in SHORTCUTS.iter().enumerate() {
            assert!(SHORTCUTS[index + 1..]
                .iter()
                .all(|other| other.name != entry.name));
            assert_ne!(entry.modifiers, 0);
        }
    }

    #[test]
    fn keyboard_tracker_matches_shortcuts_from_held_modifiers() {
        let mut tracker = KeyboardTracker::default();
        assert_eq!(
            tracker.handle_raw(VK_LCONTROL as u16, 0x1D, 0),
            KeyPress::Press { vk: VK_LCONTROL }
        );
        assert_eq!(tracker.shortcut_for(VK_LCONTROL), None);
        let c_press = tracker.handle_raw(b'C' as u16, 0x2E, 0);
        assert_eq!(c_press, KeyPress::Press { vk: b'C' });
        let index = tracker.shortcut_for(b'C').expect("Ctrl+C whitelist entry");
        assert_eq!(SHORTCUTS[index].name, "Ctrl+C");

        tracker.handle_raw(VK_RSHIFT as u16, 0x36, 0);
        assert_eq!(tracker.shortcut_for(b'C'), None);
        assert_eq!(
            tracker.shortcut_for(VK_ESCAPE).map(|i| SHORTCUTS[i].name),
            Some("Ctrl+Shift+Esc")
        );

        // Releasing the only held ctrl leaves Shift alone, which matches no entry.
        tracker.handle_raw(VK_LCONTROL as u16, 0x1D, RAW_KEY_BREAK);
        assert_eq!(tracker.shortcut_for(VK_ESCAPE), None);
        tracker.reset();
        assert_eq!(tracker.shortcut_for(b'C'), None);
    }

    #[test]
    fn shortcut_counts_roll_by_logical_day_and_skip_modifiers() {
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        let flags = InputCollectionFlags {
            totals: true,
            keys: true,
            shortcuts: true,
        };
        let ctrl_c = match_shortcut(MOD_CTRL, b'C').unwrap();
        let ctrl_v = match_shortcut(MOD_CTRL, b'V').unwrap();
        aggregator.record_shortcut(Some("editor.exe"), "2026-12-15", ctrl_c, flags, &mut out);
        aggregator.record_shortcut(Some("editor.exe"), "2026-12-15", ctrl_c, flags, &mut out);
        aggregator.record_shortcut(Some("editor.exe"), "2026-12-15", ctrl_v, flags, &mut out);
        aggregator.record_shortcut(Some("editor.exe"), "2026-12-16", ctrl_c, flags, &mut out);
        // Modifier indices are out of range and never stored.
        aggregator.record_shortcut(
            Some("editor.exe"),
            "2026-12-16",
            SHORTCUT_COUNT,
            flags,
            &mut out,
        );
        assert_eq!(out.shortcuts.len(), 2);
        aggregator.flush(&mut out);
        assert_eq!(
            out.shortcuts
                .iter()
                .map(|row| (row.day_key.as_str(), row.combo, row.count))
                .collect::<Vec<_>>(),
            vec![
                ("2026-12-15", "Ctrl+C", 2),
                ("2026-12-15", "Ctrl+V", 1),
                ("2026-12-16", "Ctrl+C", 1),
            ]
        );
    }

    #[test]
    fn shortcut_collection_requires_separate_consent_and_eligible_foreground() {
        let mut aggregator = InputAggregator::new();
        let mut out = InputFlush::default();
        let ctrl_c = match_shortcut(MOD_CTRL, b'C').unwrap();
        let totals_only = InputCollectionFlags {
            totals: true,
            keys: true,
            shortcuts: false,
        };
        aggregator.record_shortcut(
            Some("editor.exe"),
            "2026-12-15",
            ctrl_c,
            totals_only,
            &mut out,
        );
        let shortcuts_only = InputCollectionFlags {
            totals: true,
            keys: false,
            shortcuts: true,
        };
        aggregator.record_shortcut(None, "2026-12-15", ctrl_c, shortcuts_only, &mut out);
        aggregator.flush(&mut out);
        assert!(out.shortcuts.is_empty());
    }

    #[test]
    fn session_counts_real_key_sequence_and_rejects_repeats() {
        let base = 1_800_000_000_000i64;
        let flags = InputCollectionFlags {
            totals: true,
            keys: true,
            shortcuts: true,
        };
        let mut session = InputSession::new();
        let mut out = InputFlush::default();
        let press_ctrl = |s: &mut InputSession, out: &mut InputFlush| {
            s.handle_key_raw(
                base + 10,
                Some("editor.exe"),
                "2026-12-15",
                flags,
                0xA2,
                0x1D,
                0,
                out,
            );
        };
        let press_c = |s: &mut InputSession, out: &mut InputFlush| {
            s.handle_key_raw(
                base + 20,
                Some("editor.exe"),
                "2026-12-15",
                flags,
                b'C' as u16,
                0x2E,
                0,
                out,
            );
        };
        press_ctrl(&mut session, &mut out);
        press_c(&mut session, &mut out);
        // Auto-repeat while C stays down is filtered.
        press_c(&mut session, &mut out);
        session.handle_key_raw(
            base + 30,
            Some("editor.exe"),
            "2026-12-15",
            flags,
            b'C' as u16,
            0x2E,
            RAW_KEY_BREAK,
            &mut out,
        );
        press_c(&mut session, &mut out);
        session.flush(&mut out);

        let keys: i64 = out.keys.iter().map(|row| row.count).sum();
        assert_eq!(keys, 3); // Ctrl, C, C (the repeat and release are not counted)
        assert_eq!(out.usage[0].counts.keys, 3);
        let ctrl_c: i64 = out
            .shortcuts
            .iter()
            .filter(|row| row.combo == "Ctrl+C")
            .map(|row| row.count)
            .sum();
        assert_eq!(ctrl_c, 2);
    }

    #[test]
    fn session_handles_mouse_wheel_and_pointer_samples() {
        let base = 1_800_000_000_000i64;
        let mut session = InputSession::new();
        let mut out = InputFlush::default();
        session.handle_button(
            base,
            Some("editor.exe"),
            MouseButton::Right,
            TOTALS_ONLY,
            &mut out,
        );
        session.handle_wheel(base + 1, Some("editor.exe"), 60, TOTALS_ONLY, &mut out);
        session.handle_wheel(base + 2, Some("editor.exe"), 60, TOTALS_ONLY, &mut out);
        session.handle_pointer(
            base + 3,
            Some("editor.exe"),
            0,
            0,
            96.0,
            TOTALS_ONLY,
            &mut out,
        );
        session.handle_pointer(
            base + 4,
            Some("editor.exe"),
            96,
            0,
            96.0,
            TOTALS_ONLY,
            &mut out,
        );
        session.flush(&mut out);
        assert_eq!(out.usage.len(), 1);
        let counts = out.usage[0].counts;
        assert_eq!(counts.right_clicks, 1);
        assert_eq!(counts.scroll_ticks, 1);
        assert_eq!(counts.mouse_distance_mm, 25);

        // Reset drops held keys and pointer reference without losing flushed counts.
        session.reset();
        session.handle_pointer(
            base + 5,
            Some("editor.exe"),
            192,
            0,
            96.0,
            TOTALS_ONLY,
            &mut out,
        );
        session.flush(&mut out);
        assert_eq!(out.usage.len(), 1);
    }

    #[test]
    fn effective_flags_stop_collection_for_pause_lock_and_suspend() {
        use crate::settings::ExtensionSettings;
        let settings = ExtensionSettings {
            input_tracking: true,
            input_key_details: true,
            input_shortcuts: true,
            companion_mode: false,
        };
        assert_eq!(
            effective_flags(&settings, false, false, false),
            InputCollectionFlags {
                totals: true,
                keys: true,
                shortcuts: true,
            }
        );
        for (paused, locked, suspended) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            assert_eq!(
                effective_flags(&settings, paused, locked, suspended),
                InputCollectionFlags::NONE
            );
        }
        assert_eq!(
            effective_flags(&ExtensionSettings::default(), false, false, false),
            InputCollectionFlags::NONE
        );
    }

    #[test]
    fn local_day_key_formats_calendar_date() {
        let key = local_day_key(1_800_000_000_000);
        assert_eq!(key.len(), 10);
        assert_eq!(key.as_bytes()[4], b'-');
        assert_eq!(key.as_bytes()[7], b'-');
        assert!(key.bytes().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        }));
        assert_eq!(
            key,
            local_day_key_at(
                1_800_000_000_000,
                crate::day_boundary::DayBoundary::default()
            )
        );
    }
    #[test]
    fn local_day_key_at_respects_custom_boundary() {
        use chrono::TimeZone;
        let early = chrono::Local
            .with_ymd_and_hms(2026, 12, 16, 2, 30, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let boundary = crate::day_boundary::DayBoundary::from_hhmm(4, 0);
        assert_eq!(local_day_key_at(early, boundary), "2026-12-15");
        let after = chrono::Local
            .with_ymd_and_hms(2026, 12, 16, 4, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        assert_eq!(local_day_key_at(after, boundary), "2026-12-16");
        assert_eq!(
            local_day_key_at(early, crate::day_boundary::DayBoundary::default()),
            "2026-12-16"
        );
    }
}
