//! Ghostty OSC 7501 Program Status Protocol 纯逻辑：编码、校验、状态推导与去重。

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;

pub const APP_ID: &str = "dsh-glance";
pub const STATUS_ENV: &str = "DSH_GLANCE_PROGRAM_STATUS";
pub const MAX_SEQUENCE_BYTES: usize = 4096;
pub const MAX_MSG_DECODED_BYTES: usize = 2048;
pub const MAX_MSG_ENCODED_BYTES: usize = 2732;
pub const MAX_TITLE_DECODED_BYTES: usize = 192;
pub const MAX_TITLE_ENCODED_BYTES: usize = 256;
pub const MAX_APP_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramState {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

impl ProgramState {
    fn wire(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedKind {
    Permission,
    Question,
    Auth,
}

impl BlockedKind {
    fn wire(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
            Self::Auth => "auth",
        }
    }
}

/// 合法的 blocked kind 字符串到枚举；非法值返回 None（整条报告将被拒绝）。
pub fn parse_blocked_kind(value: &str) -> Option<BlockedKind> {
    match value {
        "permission" => Some(BlockedKind::Permission),
        "question" => Some(BlockedKind::Question),
        "auth" => Some(BlockedKind::Auth),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramStatusReport {
    pub state: ProgramState,
    pub app: String,
    pub kind: Option<BlockedKind>,
    pub progress: Option<u8>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

impl ProgramStatusReport {
    fn basic(state: ProgramState) -> Self {
        Self {
            state,
            app: APP_ID.to_owned(),
            kind: None,
            progress: None,
            title: None,
            msg: None,
        }
    }
}

pub fn is_valid_program_app(app: &str) -> bool {
    !app.is_empty()
        && app.len() <= MAX_APP_BYTES
        && app
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'+' | b'-'))
}

pub fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    let mut end = 0;
    for (index, character) in text.char_indices() {
        let next = index + character.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    &text[..end]
}

pub fn sanitize_program_text(text: &str) -> String {
    let mut replaced = String::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        let forbidden = code <= 0x1F
            || (0x7F..=0x9F).contains(&code)
            || (0x202A..=0x202E).contains(&code)
            || (0x2066..=0x2069).contains(&code);
        if forbidden {
            replaced.push(' ');
        } else {
            replaced.push(character);
        }
    }
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn encode_text_field(
    raw: Option<&str>,
    max_decoded: usize,
    max_encoded: usize,
) -> Result<Option<String>, ()> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let sanitized = sanitize_program_text(raw);
    let truncated = truncate_utf8(&sanitized, max_decoded);
    if truncated.is_empty() {
        return Ok(None);
    }
    let encoded = STANDARD.encode(truncated.as_bytes());
    if encoded.len() > max_encoded {
        return Err(());
    }
    Ok(Some(encoded))
}

/// 编码完整 OSC 7501 序列；任何非法组合返回 None，调用方跳过整条写入。
pub fn encode_program_status(report: &ProgramStatusReport) -> Option<String> {
    if !is_valid_program_app(&report.app) {
        return None;
    }
    if report.kind.is_some() && report.state != ProgramState::Blocked {
        return None;
    }
    if let Some(progress) = report.progress {
        if !matches!(report.state, ProgramState::Working | ProgramState::Blocked) || progress > 100
        {
            return None;
        }
    }
    let title = encode_text_field(
        report.title.as_deref(),
        MAX_TITLE_DECODED_BYTES,
        MAX_TITLE_ENCODED_BYTES,
    )
    .ok()?;
    let msg = encode_text_field(
        report.msg.as_deref(),
        MAX_MSG_DECODED_BYTES,
        MAX_MSG_ENCODED_BYTES,
    )
    .ok()?;

    let mut body = format!("state={}:app={}", report.state.wire(), report.app);
    if report.state == ProgramState::Blocked {
        if let Some(kind) = report.kind {
            body.push_str(&format!(":kind={}", kind.wire()));
        }
    }
    if let Some(progress) = report.progress {
        body.push_str(&format!(":progress={progress}"));
    }
    if let Some(title) = title {
        body.push_str(&format!(":title={title}"));
    }
    if let Some(msg) = msg {
        body.push_str(&format!(":msg={msg}"));
    }
    let sequence = format!("\x1b]7501;{body}\x1b\\");
    (sequence.len() <= MAX_SEQUENCE_BYTES).then_some(sequence)
}

/// 仅当 stdout 是交互 TTY 且环境变量未关闭时为 true（不 trim，对齐参考 isEnvTruthy）。
pub fn supports_program_status(
    stdout_is_tty: bool,
    env_lookup: &dyn Fn(&str) -> Option<String>,
) -> bool {
    if !stdout_is_tty {
        return false;
    }
    match env_lookup(STATUS_ENV) {
        None => true,
        Some(value) if value.is_empty() => true,
        Some(value) => matches!(
            value.to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedInfo {
    pub kind: BlockedKind,
    pub summary: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiveRound {
    Working,
    Completed { msg: Option<String> },
    Failed { msg: Option<String> },
    Stopped,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSignals {
    pub bot_key: Option<String>,
    pub bot_title: Option<String>,
    pub pending: Option<BlockedInfo>,
    pub busy: bool,
    pub live_round: Option<LiveRound>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TerminalState {
    Done { _msg: Option<String> },
    Error { msg: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct OscTracker {
    bot_key: Option<String>,
    bot_title: Option<String>,
    live_working: bool,
    terminal: Option<TerminalState>,
    round_epoch: u64,
    last_emitted: Option<(u64, String)>,
    last_state: Option<ProgramState>,
}

impl OscTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换 bot：重置 latch/终态/去重，固定产出并记录一条新的 idle（带新 title）。
    pub fn switch_bot(&mut self, bot_key: Option<String>, title: Option<String>) -> Option<String> {
        self.bot_key = bot_key;
        self.bot_title = title;
        self.live_working = false;
        self.terminal = None;
        self.round_epoch = self.round_epoch.wrapping_add(1);
        self.last_emitted = None;
        let report = ProgramStatusReport {
            title: self.effective_title(),
            ..ProgramStatusReport::basic(ProgramState::Idle)
        };
        let sequence = encode_program_status(&report)?;
        self.record_emitted(sequence.clone(), ProgramState::Idle);
        Some(sequence)
    }

    /// 开始新一轮 live run：清掉上一轮终态与去重标记并递增轮次 epoch。
    pub fn begin_round(&mut self) {
        self.live_working = false;
        self.terminal = None;
        self.round_epoch = self.round_epoch.wrapping_add(1);
        self.last_emitted = None;
    }

    pub fn observe(&mut self, signals: &StatusSignals) -> Option<String> {
        self.bot_key = signals.bot_key.clone();
        self.bot_title = signals.bot_title.clone();

        let live_round = signals.live_round.as_ref();
        if matches!(live_round, Some(LiveRound::Working)) {
            self.live_working = true;
        }

        let (state, kind, msg) = if let Some(pending) = &signals.pending {
            self.terminal = None;
            (
                ProgramState::Blocked,
                Some(pending.kind),
                pending
                    .summary
                    .clone()
                    .filter(|summary| !summary.is_empty()),
            )
        } else if signals.busy || matches!(live_round, Some(LiveRound::Working)) {
            (ProgramState::Working, None, None)
        } else {
            match live_round {
                Some(LiveRound::Completed { msg }) => self.finish_live(false, msg.clone()),
                Some(LiveRound::Failed { msg }) => self.finish_live(true, msg.clone()),
                Some(LiveRound::Stopped) | Some(LiveRound::Interrupted) => {
                    self.terminal = None;
                    self.live_working = false;
                    (ProgramState::Idle, None, None)
                }
                Some(LiveRound::Working) => (ProgramState::Working, None, None),
                None => match &self.terminal {
                    Some(TerminalState::Done { .. }) => (ProgramState::Done, None, None),
                    Some(TerminalState::Error { msg }) => (ProgramState::Error, None, msg.clone()),
                    None => (ProgramState::Idle, None, None),
                },
            }
        };

        let report = ProgramStatusReport {
            state,
            app: APP_ID.to_owned(),
            kind,
            progress: None,
            title: self.effective_title(),
            msg,
        };
        let sequence = encode_program_status(&report)?;
        if self
            .last_emitted
            .as_ref()
            .is_some_and(|(epoch, last)| *epoch == self.round_epoch && last == &sequence)
        {
            return None;
        }
        self.record_emitted(sequence.clone(), state);
        Some(sequence)
    }

    fn finish_live(
        &mut self,
        is_error: bool,
        msg: Option<String>,
    ) -> (ProgramState, Option<BlockedKind>, Option<String>) {
        match &self.terminal {
            Some(TerminalState::Done { .. }) => (ProgramState::Done, None, None),
            Some(TerminalState::Error { msg }) => (ProgramState::Error, None, msg.clone()),
            None => {
                if !self.live_working {
                    return (ProgramState::Idle, None, None);
                }
                self.live_working = false;
                if is_error {
                    self.terminal = Some(TerminalState::Error { msg: msg.clone() });
                    (ProgramState::Error, None, msg)
                } else {
                    self.terminal = Some(TerminalState::Done { _msg: msg });
                    (ProgramState::Done, None, None)
                }
            }
        }
    }

    fn effective_title(&self) -> Option<String> {
        self.bot_title
            .clone()
            .or_else(|| self.bot_key.clone())
            .filter(|title| !title.is_empty())
    }

    fn record_emitted(&mut self, sequence: String, state: ProgramState) {
        self.last_emitted = Some((self.round_epoch, sequence));
        self.last_state = Some(state);
    }

    pub fn last_state(&self) -> Option<ProgramState> {
        self.last_state
    }

    pub fn live_working_observed(&self) -> bool {
        self.live_working
    }
}

#[cfg(test)]
mod tests {
    use super::{
        encode_program_status, is_valid_program_app, parse_blocked_kind, sanitize_program_text,
        supports_program_status, truncate_utf8, BlockedInfo, BlockedKind, LiveRound, OscTracker,
        ProgramState, ProgramStatusReport, StatusSignals, APP_ID, MAX_MSG_DECODED_BYTES,
        MAX_MSG_ENCODED_BYTES, MAX_SEQUENCE_BYTES, MAX_TITLE_DECODED_BYTES,
        MAX_TITLE_ENCODED_BYTES, STATUS_ENV,
    };
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine as _;

    fn report(state: ProgramState) -> ProgramStatusReport {
        ProgramStatusReport {
            state,
            app: APP_ID.to_owned(),
            kind: None,
            progress: None,
            title: None,
            msg: None,
        }
    }

    fn sequence<'a>(sequence: &'a str, key: &str) -> &'a str {
        let body = sequence
            .strip_prefix("\x1b]7501;")
            .and_then(|body| body.strip_suffix("\x1b\\"))
            .expect("wrapped sequence");
        body.split(':')
            .find_map(|pair| {
                pair.strip_prefix(key)
                    .and_then(|rest| rest.strip_prefix('='))
            })
            .expect("field present")
    }

    fn decode_field(seq: &str, key: &str) -> String {
        let raw = STANDARD
            .decode(sequence(seq, key).as_bytes())
            .expect("valid base64");
        String::from_utf8(raw).expect("valid utf8")
    }

    fn signals() -> StatusSignals {
        StatusSignals {
            bot_key: Some("bot-a".to_owned()),
            bot_title: Some("Bot A".to_owned()),
            pending: None,
            busy: false,
            live_round: None,
        }
    }

    #[test]
    fn exact_wire_format_idle_working_blocked_done_error() {
        let idle = encode_program_status(&report(ProgramState::Idle)).expect("idle");
        assert_eq!(
            idle.as_bytes(),
            b"\x1b]7501;state=idle:app=dsh-glance\x1b\\"
        );

        let mut working = report(ProgramState::Working);
        working.title = Some("Bot A".to_owned());
        working.msg = Some("hello".to_owned());
        let working = encode_program_status(&working).expect("working");
        assert_eq!(
            working.as_bytes(),
            b"\x1b]7501;state=working:app=dsh-glance:title=Qm90IEE=:msg=aGVsbG8=\x1b\\"
        );

        for (kind, wire) in [
            (BlockedKind::Permission, "permission"),
            (BlockedKind::Question, "question"),
            (BlockedKind::Auth, "auth"),
        ] {
            let mut blocked = report(ProgramState::Blocked);
            blocked.kind = Some(kind);
            let encoded = encode_program_status(&blocked).expect("blocked kind");
            let expected = format!("\x1b]7501;state=blocked:app=dsh-glance:kind={wire}\x1b\\");
            assert_eq!(encoded.as_bytes(), expected.as_bytes());
        }
        let blocked_no_kind =
            encode_program_status(&report(ProgramState::Blocked)).expect("blocked no kind");
        assert_eq!(
            blocked_no_kind.as_bytes(),
            b"\x1b]7501;state=blocked:app=dsh-glance\x1b\\"
        );

        let mut wrong_kind = report(ProgramState::Working);
        wrong_kind.kind = Some(BlockedKind::Permission);
        assert_eq!(encode_program_status(&wrong_kind), None);
        assert_eq!(parse_blocked_kind("approval"), None);
        assert_eq!(parse_blocked_kind("view"), None);
        assert_eq!(
            parse_blocked_kind("permission"),
            Some(BlockedKind::Permission)
        );

        let mut done = report(ProgramState::Done);
        done.title = Some("Bot A".to_owned());
        done.msg = Some("finished".to_owned());
        let done = encode_program_status(&done).expect("done");
        assert_eq!(
            done.as_bytes(),
            b"\x1b]7501;state=done:app=dsh-glance:title=Qm90IEE=:msg=ZmluaXNoZWQ=\x1b\\"
        );
        let mut not_done = report(ProgramState::Done);
        not_done.title = Some("Bot A".to_owned());
        let not_done = encode_program_status(&not_done).expect("done title only");
        assert!(!not_done.contains(":msg="));

        let mut failed = report(ProgramState::Error);
        failed.title = Some("Bot A".to_owned());
        failed.msg = Some("出了错".to_owned());
        let failed = encode_program_status(&failed).expect("error");
        assert_eq!(decode_field(&failed, "msg"), "出了错");
        assert!(failed.ends_with("\x1b\\"));
        assert!(!failed.ends_with('\u{7}'));
    }

    #[test]
    fn base64_padding_empty_fields_and_app_validation() {
        let mut short = report(ProgramState::Working);
        short.title = Some("f".to_owned());
        let encoded = encode_program_status(&short).expect("short");
        assert_eq!(sequence(&encoded, "title"), "Zg==");

        let mut blank = report(ProgramState::Working);
        blank.title = Some(" \n\t ".to_owned());
        blank.msg = Some("   ".to_owned());
        let encoded = encode_program_status(&blank).expect("blank omitted");
        assert!(!encoded.contains(":title="));
        assert!(!encoded.contains(":msg="));

        assert!(is_valid_program_app("dsh-glance"));
        assert!(is_valid_program_app("A_.+-9"));
        assert!(is_valid_program_app(&"a".repeat(32)));
        for invalid in [
            String::new(),
            "a".repeat(33),
            "has space".to_owned(),
            "has:colon".to_owned(),
            "semi;colon".to_owned(),
            "中文".to_owned(),
        ] {
            assert!(!is_valid_program_app(&invalid), "{invalid:?}");
        }
        let mut bad_app = report(ProgramState::Idle);
        bad_app.app = "bad app".to_owned();
        assert_eq!(encode_program_status(&bad_app), None);
        let mut max_app = report(ProgramState::Idle);
        max_app.app = "a".repeat(32);
        assert!(encode_program_status(&max_app).is_some());
    }

    #[test]
    fn progress_validation_and_order() {
        for state in [ProgramState::Working, ProgramState::Blocked] {
            for progress in [0u8, 100] {
                let mut item = report(state);
                item.progress = Some(progress);
                let encoded = encode_program_status(&item).expect("valid progress");
                assert!(encoded.contains(&format!(":progress={progress}")));
            }
            for progress in [101u8, 255] {
                let mut item = report(state);
                item.progress = Some(progress);
                item.title = Some("kept".to_owned());
                assert_eq!(encode_program_status(&item), None);
            }
        }
        for state in [ProgramState::Idle, ProgramState::Done, ProgramState::Error] {
            let mut item = report(state);
            item.progress = Some(0);
            assert_eq!(encode_program_status(&item), None);
        }
        let mut blocked_no_kind = report(ProgramState::Blocked);
        blocked_no_kind.progress = Some(50);
        assert_eq!(
            encode_program_status(&blocked_no_kind)
                .expect("blocked progress")
                .as_bytes(),
            b"\x1b]7501;state=blocked:app=dsh-glance:progress=50\x1b\\"
        );
    }

    #[test]
    fn title_and_message_limits_truncate_on_char_boundaries() {
        let mut title_max = report(ProgramState::Working);
        title_max.title = Some("a".repeat(MAX_TITLE_DECODED_BYTES));
        let encoded = encode_program_status(&title_max).expect("title max");
        let field = sequence(&encoded, "title");
        assert_eq!(field.len(), MAX_TITLE_ENCODED_BYTES);
        assert_eq!(
            decode_field(&encoded, "title").len(),
            MAX_TITLE_DECODED_BYTES
        );

        let mut title_over = report(ProgramState::Working);
        title_over.title = Some("a".repeat(MAX_TITLE_DECODED_BYTES + 1));
        let encoded = encode_program_status(&title_over).expect("title truncated");
        assert_eq!(
            decode_field(&encoded, "title").len(),
            MAX_TITLE_DECODED_BYTES
        );

        let mut title_cjk = report(ProgramState::Working);
        title_cjk.title = Some("汉".repeat(65));
        let encoded = encode_program_status(&title_cjk).expect("cjk title");
        let decoded = decode_field(&encoded, "title");
        assert_eq!(decoded, "汉".repeat(64));
        assert_eq!(decoded.len(), MAX_TITLE_DECODED_BYTES);

        let mut msg_max = report(ProgramState::Working);
        msg_max.msg = Some("b".repeat(MAX_MSG_DECODED_BYTES));
        let encoded = encode_program_status(&msg_max).expect("msg max");
        assert_eq!(sequence(&encoded, "msg").len(), MAX_MSG_ENCODED_BYTES);
        assert_eq!(decode_field(&encoded, "msg").len(), MAX_MSG_DECODED_BYTES);

        let mut msg_over = report(ProgramState::Working);
        msg_over.msg = Some("b".repeat(MAX_MSG_DECODED_BYTES + 1));
        let encoded = encode_program_status(&msg_over).expect("msg truncated");
        assert_eq!(decode_field(&encoded, "msg").len(), MAX_MSG_DECODED_BYTES);

        let mut msg_cjk = report(ProgramState::Working);
        msg_cjk.msg = Some("汉".repeat(683));
        let encoded = encode_program_status(&msg_cjk).expect("cjk msg");
        let decoded = decode_field(&encoded, "msg");
        assert_eq!(decoded.len(), 2046);
        assert_eq!(decoded.chars().count(), 682);

        let mut both = report(ProgramState::Working);
        both.title = Some("a".repeat(300));
        both.msg = Some("b".repeat(3000));
        let encoded = encode_program_status(&both).expect("both max");
        assert!(encoded.len() <= MAX_SEQUENCE_BYTES);
        let body = encoded
            .strip_prefix("\x1b]7501;")
            .and_then(|value| value.strip_suffix("\x1b\\"))
            .expect("body");
        assert!(body.bytes().all(|byte| byte >= 0x20 && byte != 0x7f));
    }

    #[test]
    fn sanitize_and_truncate_handle_controls_bidi_and_whitespace() {
        let raw = "  A\x00B\x1bC\n\tD\r E \u{7f}\u{85}\u{202e}\u{2066}F  ";
        assert_eq!(sanitize_program_text(raw), "A B C D E F");
        assert_eq!(sanitize_program_text("你好，世界！"), "你好，世界！");
        assert_eq!(sanitize_program_text("  "), "");
        assert_eq!(truncate_utf8("aé中", 1), "a");
        assert_eq!(truncate_utf8("aé中", 2), "a");
        assert_eq!(truncate_utf8("aé中", 3), "aé");
        assert_eq!(truncate_utf8("aé中", 5), "aé");
        assert_eq!(truncate_utf8("aé中", 6), "aé中");
    }

    #[test]
    fn tracker_switch_bot_emits_idle_and_resets_dedupe() {
        let mut tracker = OscTracker::new();
        let idle = tracker
            .switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()))
            .expect("first idle");
        assert_eq!(sequence(&idle, "state"), "idle");
        assert_eq!(decode_field(&idle, "title"), "Bot A");
        assert!(!idle.contains(":msg="));
        assert_eq!(tracker.last_state(), Some(ProgramState::Idle));

        let idle_none = tracker.switch_bot(None, None).expect("no bot idle");
        assert_eq!(
            idle_none.as_bytes(),
            b"\x1b]7501;state=idle:app=dsh-glance\x1b\\"
        );
        let again = tracker
            .switch_bot(None, None)
            .expect("repeat switch forces idle");
        assert_eq!(again, idle_none);
    }

    #[test]
    fn tracker_priority_blocked_over_busy_and_working() {
        let mut tracker = OscTracker::new();
        tracker.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        let mut working_signals = signals();
        working_signals.busy = true;
        let working = tracker.observe(&working_signals).expect("working");
        assert_eq!(sequence(&working, "state"), "working");

        let mut blocked_signals = signals();
        blocked_signals.busy = true;
        blocked_signals.live_round = Some(LiveRound::Working);
        blocked_signals.pending = Some(BlockedInfo {
            kind: BlockedKind::Permission,
            summary: Some("Allow tool call".to_owned()),
        });
        let blocked = tracker.observe(&blocked_signals).expect("blocked");
        assert_eq!(sequence(&blocked, "state"), "blocked");
        assert_eq!(sequence(&blocked, "kind"), "permission");
        assert_eq!(decode_field(&blocked, "msg"), "Allow tool call");
    }

    #[test]
    fn tracker_latch_requires_live_working_before_done_or_error() {
        let mut tracker = OscTracker::new();
        tracker.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        let mut working = signals();
        working.live_round = Some(LiveRound::Working);
        assert!(tracker.observe(&working).is_some());
        assert!(tracker.live_working_observed());
        let mut completed = signals();
        completed.live_round = Some(LiveRound::Completed { msg: None });
        let done = tracker.observe(&completed).expect("done");
        assert_eq!(sequence(&done, "state"), "done");
        assert_eq!(tracker.last_state(), Some(ProgramState::Done));

        let mut fresh = OscTracker::new();
        fresh.switch_bot(None, None);
        let idle = fresh
            .observe(&completed)
            .expect("idle sequence, never done");
        assert_eq!(sequence(&idle, "state"), "idle");
        assert_eq!(fresh.last_state(), Some(ProgramState::Idle));

        let mut failed_signals = signals();
        failed_signals.live_round = Some(LiveRound::Failed {
            msg: Some("boom".to_owned()),
        });
        let mut fresh_failed = OscTracker::new();
        fresh_failed.switch_bot(None, None);
        let idle = fresh_failed.observe(&failed_signals).expect("idle");
        assert_eq!(sequence(&idle, "state"), "idle");

        let mut started = OscTracker::new();
        started.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        started.observe(&working);
        let error = started.observe(&failed_signals).expect("error");
        assert_eq!(sequence(&error, "state"), "error");
        assert_eq!(decode_field(&error, "msg"), "boom");
        assert_eq!(started.last_state(), Some(ProgramState::Error));
    }

    #[test]
    fn tracker_stopped_interrupted_and_resumed_latch() {
        let mut tracker = OscTracker::new();
        tracker.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        let mut working = signals();
        working.live_round = Some(LiveRound::Working);
        tracker.observe(&working);

        let mut stopped = signals();
        stopped.live_round = Some(LiveRound::Stopped);
        let idle = tracker.observe(&stopped).expect("idle on stopped");
        assert_eq!(sequence(&idle, "state"), "idle");
        assert!(!tracker.live_working_observed());

        let mut interrupted = signals();
        interrupted.live_round = Some(LiveRound::Interrupted);
        let mut tracker2 = OscTracker::new();
        tracker2.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        tracker2.observe(&working);
        let idle = tracker2.observe(&interrupted).expect("idle on interrupted");
        assert_eq!(sequence(&idle, "state"), "idle");
        let resumed = tracker2.observe(&working).expect("working again");
        assert_eq!(sequence(&resumed, "state"), "working");
        let mut completed = signals();
        completed.live_round = Some(LiveRound::Completed { msg: None });
        let done = tracker2.observe(&completed).expect("done after resume");
        assert_eq!(sequence(&done, "state"), "done");
    }

    #[test]
    fn tracker_terminal_state_persists_and_new_round_can_repeat_same_result() {
        let mut tracker = OscTracker::new();
        tracker.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        let mut working = signals();
        working.live_round = Some(LiveRound::Working);
        tracker.observe(&working);
        let mut completed = signals();
        completed.live_round = Some(LiveRound::Completed { msg: None });
        let done = tracker.observe(&completed).expect("first done");
        assert_eq!(sequence(&done, "state"), "done");
        assert_eq!(tracker.observe(&completed), None);
        let mut quiet = signals();
        quiet.live_round = None;
        assert_eq!(tracker.observe(&quiet), None);
        assert_eq!(tracker.last_state(), Some(ProgramState::Done));

        tracker.begin_round();
        assert!(tracker.observe(&working).is_some());
        let done_again = tracker.observe(&completed).expect("new round done");
        assert_eq!(done_again, done);

        tracker.begin_round();
        let mut failed = signals();
        failed.live_round = Some(LiveRound::Failed {
            msg: Some("boom".to_owned()),
        });
        let idle = tracker.observe(&failed).expect("no latch -> idle");
        assert_eq!(sequence(&idle, "state"), "idle");
        assert_eq!(tracker.last_state(), Some(ProgramState::Idle));

        tracker.begin_round();
        tracker.observe(&working);
        let error = tracker.observe(&failed).expect("error with latch");
        assert_eq!(sequence(&error, "state"), "error");
        assert_eq!(tracker.observe(&failed), None);
        assert_eq!(tracker.observe(&quiet), None);
        assert_eq!(tracker.last_state(), Some(ProgramState::Error));
    }

    #[test]
    fn tracker_blocked_resume_working_and_dedupe() {
        let mut tracker = OscTracker::new();
        tracker.switch_bot(Some("bot-a".to_owned()), Some("Bot A".to_owned()));
        let mut pending = signals();
        pending.pending = Some(BlockedInfo {
            kind: BlockedKind::Question,
            summary: Some("Which option?".to_owned()),
        });
        let blocked = tracker.observe(&pending).expect("blocked");
        assert_eq!(sequence(&blocked, "state"), "blocked");
        assert_eq!(sequence(&blocked, "kind"), "question");
        assert_eq!(tracker.observe(&pending), None);

        let mut working = signals();
        working.live_round = Some(LiveRound::Working);
        let working_seq = tracker.observe(&working).expect("resumed working");
        assert_eq!(sequence(&working_seq, "state"), "working");

        let mut second_pending = pending.clone();
        second_pending.pending = Some(BlockedInfo {
            kind: BlockedKind::Auth,
            summary: Some("Needs login".to_owned()),
        });
        let second = tracker.observe(&second_pending).expect("new blocked");
        assert_eq!(sequence(&second, "kind"), "auth");
        let back_working = tracker.observe(&working).expect("working again");
        assert_eq!(sequence(&back_working, "state"), "working");

        let mut retitled = working.clone();
        retitled.bot_title = Some("Bot B".to_owned());
        let titled = tracker.observe(&retitled).expect("title change emits");
        assert_eq!(decode_field(&titled, "title"), "Bot B");

        let mut busy = signals();
        busy.busy = true;
        let busy_seq = tracker.observe(&busy).expect("busy working");
        assert_eq!(tracker.observe(&busy), None);
        assert_eq!(tracker.observe(&busy), None);
        let _ = busy_seq;
    }

    #[test]
    fn program_status_gating_respects_tty_and_exact_truthy_values() {
        let missing: &dyn Fn(&str) -> Option<String> = &|_| None;
        assert!(!supports_program_status(false, missing));
        assert!(supports_program_status(true, missing));

        let empty = |key: &str| (key == STATUS_ENV).then(String::new);
        assert!(supports_program_status(true, &empty));
        for truthy in ["1", "true", "TRUE", "ON", "Yes"] {
            let lookup = |key: &str| (key == STATUS_ENV).then(|| truthy.to_owned());
            assert!(supports_program_status(true, &lookup), "{truthy:?}");
            let non_tty = |_: &str| Some("true".to_owned());
            assert!(!supports_program_status(false, &non_tty));
        }
        for falsy in [
            "0", "false", "FALSE", "no", "off", " off ", "   ", " yes ", " true ", "enabled",
        ] {
            let lookup = |key: &str| (key == STATUS_ENV).then(|| falsy.to_owned());
            assert!(!supports_program_status(true, &lookup), "{falsy:?}");
        }
        let other_key = |key: &str| (key != STATUS_ENV).then(|| "1".to_owned());
        assert!(supports_program_status(true, &other_key));
    }
}
