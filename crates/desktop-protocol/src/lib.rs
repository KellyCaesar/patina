pub use model::views::mini::MiniPreferences;
pub use model::views::preferences::{MainNavigation, MainSection};
use model::views::storage::StorageReply;
use patina_activity_model as model;
use patina_activity_model::{AppEdit, CurrentActivity};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    sync::mpsc,
    thread,
};

pub mod tools;
pub const APP_ID: &str = "Ceceliaee.Patina";
pub const WIRE_VERSION: &str = "27";
pub const MAX_PENDING: usize = 256;
const MAX_FRAME: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Target {
    Main(MainTarget),
    Notice { dialog: bool },
    Mini { focus: bool },
    RestoreMini { foreground_input: Option<u32> },
    BackgroundMini { expanded: bool },
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum MainTarget {
    Resume,
    Minimized,
    Today,
    Tool(model::ToolTarget),
    RestorePreview(PreviewPlacement),
}

/// Window placement for a single reload on the same Windows desktop.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct PreviewPlacement {
    pub normal: [i32; 4],
    pub minimized: bool,
    pub maximized: bool,
    pub maximized_bounds: Option<[i32; 4]>,
    pub window_above: Option<(usize, u32)>,
    pub foreground_input: Option<u32>,
}

#[derive(Serialize, Deserialize)]
pub enum WindowRequest {
    Update(patina_updater::Request),
    SetAutomaticUpdates(bool),
    InstallUpdate,
    OpenExternal(String),
    Storage(patina_activity_model::StorageRequest),
    Tools(tools::ToolRequest),
    HistoryMinimum(bool, i64),
    DetailZoom(Option<f32>),
    SaveMini(model::views::mini::MiniPreferences),
    HistoryZoom(Option<f32>),
    HistoryModes(Option<[u8; 2]>),
    Rules,
    ClassificationAppUsage,
    ClassificationWebUsage(std::collections::BTreeMap<String, String>),
    ClassificationMode(bool),
    DeleteApplication(String, Option<patina_activity_model::DeletionImpact>),
    DeleteWebsite(String, Option<patina_activity_model::DeletionImpact>),
    SaveRules(
        Vec<patina_activity_model::AppRule>,
        Option<patina_activity_model::WebsiteRuleDraft>,
        Vec<patina_activity_model::AppLinkEdit>,
        Vec<patina_activity_model::CategoryEdit>,
    ),
    Preferences,
    LoginStatus,
    RepairLogin,
    SavePreferences(
        patina_activity_model::AppPreferences,
        patina_activity_model::AppPreferences,
    ),
    PauseFor(Option<model::pause_schedule::PauseDuration>),
    Trends(model::DataRange, model::SeriesKind),
    InputStats {
        start_ms: i64,
        end_ms: i64,
    },
    TodayInput,
    WellnessHistory {
        limit: i64,
    },
    Achievements,
    CompanionPreferences,
    SaveCompanionPreferences(model::views::companion::CompanionPreferencesView),
    RitualHistory {
        limit: i64,
    },
    CompanionStatus,
    Report(model::report::ReportPeriod),
    TitleUsage(model::DataRange),
    TitleIntervals {
        range: model::DataRange,
        app: String,
        title: String,
        last_sample: Option<i64>,
    },
    History {
        day: i64,
        app: Option<String>,
        titles: bool,
        web: bool,
    },
    Today,
    Recent,
    Icons(Vec<String>),
    Edit(String, AppEdit),
    BlockedTitles,
    EditTitleRule {
        app: String,
        title: String,
        edit: model::window_titles::TitleRuleEdit,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum LoginStatus {
    Registered,
    Missing,
    DisabledByWindows,
    Conflict,
    Unavailable,
}

#[derive(Serialize, Deserialize)]
pub enum ToWindow {
    ClassificationChanged,
    InspectBackgroundWindows,
    UpdateChanged(Box<patina_updater::Snapshot>),
    ToolChanged {
        background: bool,
    },
    Open {
        serial: u64,
        revision: u64,
        navigation: MainNavigation,
        mini: Option<Box<model::views::mini::MiniPreferences>>,
        target: Target,
        activity: CurrentActivity,
        paused: bool,
    },
    Changed {
        revision: u64,
        activity: CurrentActivity,
        paused: bool,
    },
    Answer(u64, Result<Box<Reply>, RequestError>),
    Exit,
}

#[derive(Serialize, Deserialize)]
pub enum Reply {
    Done,
    Login(LoginStatus),
    Storage(StorageReply),
    Update(patina_updater::Snapshot),
    Zoom(f32),
    HistoryModes(([u8; 2], bool)),
    Rules(model::ClassificationRules),
    ClassificationUsage(std::collections::BTreeMap<String, model::ClassificationUsage>),
    Deletion(model::DeletionImpact),
    Preferences(model::AppPreferences),
    TitleUsage(model::window_titles::TitleReport),
    BlockedTitles(Vec<model::window_titles::BlockedTitle>),
    TitleIntervals(Vec<model::window_titles::TitleInterval>),
    Trends(model::Trends),
    History(model::HistoryDay),
    Today(model::DaySummary),
    Recent(model::Recent),
    InputStats(model::views::input_stats::InputStatsSummary),
    WellnessHistory(Vec<model::views::companion::WellnessRecord>),
    Achievements(Vec<model::views::companion::AchievementProgressView>),
    CompanionPreferences(model::views::companion::CompanionPreferencesView),
    RitualHistory(Vec<model::views::companion::RitualRecord>),
    CompanionStatus(model::views::companion::CompanionStatusView),
    Report(model::views::report::ReportView),
    Icons(Vec<(String, String)>),
    Tools(ToolList),
    Stopping(Vec<String>),
    Shortcuts(Vec<model::Shortcut>),
    Installed(tools::Installed),
    Notices(Vec<tools::Notice>),
    NoticePreferences(model::NoticePreferences),
    Panel(Vec<tools::Control>),
    Preview(tools::Preview),
}
pub type ToolList = (Vec<tools::Installed>, bool, Option<String>);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub enum RequestError {
    Rejected(String),
    Conflict(String),
    Busy,
    SequenceExhausted,
    IncompatibleVersion,
    Disconnected,
}
impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(message) | Self::Conflict(message) => f.write_str(message),
            Self::IncompatibleVersion => f.write_str("Incompatible desktop protocol version"),
            Self::Busy => f.write_str("Too many desktop requests are pending"),
            Self::SequenceExhausted => f.write_str("Desktop request sequence exhausted"),
            Self::Disconnected => f.write_str("Recording host disconnected"),
        }
    }
}
impl std::error::Error for RequestError {}

impl From<String> for RequestError {
    fn from(message: String) -> Self {
        Self::Rejected(message)
    }
}
impl From<&str> for RequestError {
    fn from(message: &str) -> Self {
        Self::Rejected(message.to_owned())
    }
}
impl ToWindow {
    pub fn answer(id: u64, response: Result<Reply, RequestError>) -> Self {
        Self::Answer(id, response.map(Box::new))
    }
}

pub trait FromReply: Sized {
    fn from_reply(reply: Reply) -> Result<Self, String>;
}

macro_rules! reply_types {
    ($($variant:ident($ty:ty)),* $(,)?) => {
        $(impl FromReply for $ty {
            fn from_reply(reply: Reply) -> Result<Self, String> {
                match reply { Reply::$variant(value) => Ok(value), _ => Err(concat!("Unexpected response to ", stringify!($variant)).into()) }
            }
        })*
    }
}
reply_types! {
    BlockedTitles(Vec<model::window_titles::BlockedTitle>),
    TitleUsage(model::window_titles::TitleReport), TitleIntervals(Vec<model::window_titles::TitleInterval>), Login(LoginStatus),
    Storage(StorageReply), Update(patina_updater::Snapshot), Zoom(f32), HistoryModes(([u8;2],bool)),
    Rules(model::ClassificationRules), Deletion(model::DeletionImpact), Preferences(model::AppPreferences),
    ClassificationUsage(std::collections::BTreeMap<String, model::ClassificationUsage>),
    Trends(model::Trends), History(model::HistoryDay), Today(model::DaySummary), Recent(model::Recent),
    InputStats(model::views::input_stats::InputStatsSummary),
    WellnessHistory(Vec<model::views::companion::WellnessRecord>),
    Achievements(Vec<model::views::companion::AchievementProgressView>),
    CompanionPreferences(model::views::companion::CompanionPreferencesView),
    RitualHistory(Vec<model::views::companion::RitualRecord>),
    Icons(Vec<(String,String)>), Tools(ToolList), Stopping(Vec<String>), Shortcuts(Vec<model::Shortcut>),
    Installed(tools::Installed), Notices(Vec<tools::Notice>), NoticePreferences(model::NoticePreferences),
    Panel(Vec<tools::Control>), Preview(tools::Preview),
}
impl FromReply for () {
    fn from_reply(reply: Reply) -> Result<Self, String> {
        match reply {
            Reply::Done | Reply::Storage(StorageReply::Done) => Ok(()),
            _ => Err("Expected a completed operation".into()),
        }
    }
}
impl FromReply for Option<String> {
    fn from_reply(reply: Reply) -> Result<Self, String> {
        match reply {
            Reply::Storage(StorageReply::Text(text)) => Ok(text),
            _ => Err("Expected a text response".into()),
        }
    }
}
#[derive(Serialize, Deserialize)]
pub enum FromWindow {
    BackgroundWindows(u64, patina_updater::BackgroundWindows),
    Open(Target),
    Navigation(MainNavigation),
    WindowScale(u16),
    MainOpened(Option<usize>),
    MainActive(bool),
    MainClosed,
    Idle(u64),
    #[serde(rename = "Query")]
    Request(u64, Box<WindowRequest>),
}

pub struct Peer<R>(BufReader<R>);

pub fn handshake<R: Read>(stream: R) -> io::Result<Peer<R>> {
    let mut reader = BufReader::new(stream);
    let mut header = Vec::new();
    reader.by_ref().take(128).read_until(b'\n', &mut header)?;
    if header != preamble().as_bytes() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            RequestError::IncompatibleVersion.to_string(),
        ));
    }
    Ok(Peer(reader))
}

pub fn read_messages<T: DeserializeOwned>(
    Peer(mut reader): Peer<impl Read>,
    mut deliver: impl FnMut(T) -> bool,
) -> io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = reader
            .by_ref()
            .take(MAX_FRAME + 1)
            .read_until(b'\n', &mut line)?;
        if size as u64 > MAX_FRAME {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "desktop message exceeds size limit",
            ));
        }
        if size == 0 {
            return Ok(());
        }
        if !deliver(serde_json::from_slice(&line)?) {
            return Ok(());
        }
    }
}

fn preamble() -> String {
    format!(
        "Patina Desktop {} {}\n",
        WIRE_VERSION,
        env!("CARGO_PKG_VERSION")
    )
}

pub fn writer<T: Serialize + Send + 'static>(
    stream: impl Write + Send + 'static,
) -> io::Result<mpsc::Sender<T>> {
    let (tx, rx) = mpsc::channel();
    thread::Builder::new()
        .name("window-pipe-write".into())
        .spawn(move || {
            let mut stream = BufWriter::new(stream);
            if stream
                .write_all(preamble().as_bytes())
                .and_then(|()| stream.flush())
                .is_err()
            {
                return;
            }
            for message in rx {
                if serde_json::to_writer(&mut stream, &message).is_err()
                    || stream
                        .write_all(b"\n")
                        .and_then(|()| stream.flush())
                        .is_err()
                {
                    break;
                }
            }
        })?;
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn window_requests_keep_the_version_two_wire_tag() {
        for frame in [
            r#"{"Query":[7,"Preferences"]}"#,
            r#"{"Query":[8,{"SaveRules":[[],null,[],[]]}]}"#,
            r#"{"Query":[8,{"SaveRules":[[{"exe":"editor.exe","name":"Editor","category":"office","color":"","track":true,"titles":true,"original":null}],null,[],[]]}]}"#,
            r#"{"Query":[8,{"SaveRules":[[{"exe":"editor.exe","name":"Notes","original_name":"Editor","category":"office","color":"","track":true,"titles":true,"original":null}],null,[],[]]}]}"#,
        ] {
            let message: FromWindow = serde_json::from_str(frame).unwrap();
            assert!(
                matches!(
                    &message,
                    FromWindow::Request(7, request) if matches!(**request, WindowRequest::Preferences)
                ) || matches!(
                    &message,
                    FromWindow::Request(8, request) if matches!(**request, WindowRequest::SaveRules(..))
                )
            );
            assert_eq!(serde_json::to_string(&message).unwrap(), frame);
        }
    }

    #[test]
    fn input_stats_request_and_reply_round_trip() {
        let request = FromWindow::Request(
            9,
            Box::new(WindowRequest::InputStats {
                start_ms: 1_000,
                end_ms: 2_000,
            }),
        );
        let encoded = serde_json::to_string(&request).unwrap();
        let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
        assert!(matches!(
            decoded,
            FromWindow::Request(9, request)
                if matches!(*request, WindowRequest::InputStats { start_ms: 1_000, end_ms: 2_000 })
        ));

        let summary = model::views::input_stats::InputStatsSummary {
            start_ms: 1_000,
            end_ms: 2_000,
            totals: model::views::input_stats::InputCountsView {
                keys: 12,
                ..Default::default()
            },
            ..Default::default()
        };
        let reply = ToWindow::answer(9, Ok(Reply::InputStats(summary.clone())));
        let encoded = serde_json::to_string(&reply).unwrap();
        let decoded: ToWindow = serde_json::from_str(&encoded).unwrap();
        assert!(matches!(
            decoded,
            ToWindow::Answer(9, Ok(reply))
                if matches!(&*reply, Reply::InputStats(value) if *value == summary)
        ));
    }

    #[test]
    fn companion_protocol_requests_and_replies_round_trip() {
        for request in [
            WindowRequest::CompanionPreferences,
            WindowRequest::SaveCompanionPreferences(
                model::views::companion::CompanionPreferencesView {
                    reduced_motion: true,
                    birthday_month: Some(12),
                    birthday_day: Some(31),
                    ..Default::default()
                },
            ),
            WindowRequest::RitualHistory { limit: 20 },
            WindowRequest::Achievements,
        ] {
            let message = FromWindow::Request(11, Box::new(request));
            let encoded = serde_json::to_string(&message).unwrap();
            let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
            assert!(matches!(decoded, FromWindow::Request(11, _)));
        }
        let replies = [
            Reply::CompanionPreferences(
                model::views::companion::CompanionPreferencesView::default(),
            ),
            Reply::RitualHistory(vec![model::views::companion::RitualRecord {
                day_key: "2026-12-16".into(),
                kind: "morning".into(),
                triggered_at_ms: 10,
            }]),
            Reply::Achievements(vec![model::views::companion::AchievementProgressView {
                id: "first_signal".into(),
                progress: 1,
                target: 1,
                unlocked_at_ms: Some(20),
            }]),
        ];
        for reply in replies {
            let message = ToWindow::answer(12, Ok(reply));
            let encoded = serde_json::to_string(&message).unwrap();
            let decoded: ToWindow = serde_json::from_str(&encoded).unwrap();
            assert!(matches!(decoded, ToWindow::Answer(12, Ok(_))));
        }
    }

    #[test]
    fn version_two_errors_keep_their_category_independent_of_diagnostics() {
        for (frame, error) in [
            (
                r#"{"Answer":[17,{"Err":{"Conflict":"changed"}}]}"#,
                RequestError::Conflict("changed".into()),
            ),
            (
                r#"{"Answer":[17,{"Err":{"Conflict":"new wording"}}]}"#,
                RequestError::Conflict("new wording".into()),
            ),
            (
                r#"{"Answer":[17,{"Err":{"Rejected":"changed"}}]}"#,
                RequestError::Rejected("changed".into()),
            ),
        ] {
            let message = ToWindow::answer(17, Err(error));
            assert_eq!(serde_json::to_string(&message).unwrap(), frame);
            let decoded: ToWindow = serde_json::from_str(frame).unwrap();
            assert!(
                matches!((message, decoded), (ToWindow::Answer(17, Err(sent)), ToWindow::Answer(17, Err(received))) if sent == received)
            );
        }
    }
    #[test]
    fn wrong_peer_cannot_deliver_a_request() {
        let mut delivered = false;
        let request = b"Patina Desktop 0 0.0.0\n{\"Idle\":2}\n";
        let err = handshake(&request[..])
            .and_then(|reader| {
                read_messages::<FromWindow>(reader, |_| {
                    delivered = true;
                    true
                })
            })
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(!delivered);
    }
    #[test]
    fn report_request_and_reply_round_trip() {
        let period = model::report::ReportPeriod::Month(2026, 12);
        let message = FromWindow::Request(31, Box::new(WindowRequest::Report(period)));
        let encoded = serde_json::to_string(&message).unwrap();
        let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
        assert!(
            matches!(decoded, FromWindow::Request(31, request) if matches!(*request, WindowRequest::Report(p) if p == period))
        );
        let report = model::views::report::assemble_report(
            model::report::ReportKind::Monthly,
            period,
            0,
            1_000,
            vec![model::views::report::ReportDay {
                start_ms: 0,
                total_ms: 1_000,
            }],
            Vec::new(),
            model::views::input_stats::InputStatsSummary::default(),
        );
        let reply = ToWindow::answer(32, Ok(Reply::Report(report.clone())));
        let encoded = serde_json::to_string(&reply).unwrap();
        let decoded: ToWindow = serde_json::from_str(&encoded).unwrap();
        assert!(
            matches!(&decoded, ToWindow::Answer(32, Ok(boxed)) if matches!(&**boxed, Reply::Report(value) if value == &report))
        );
    }

    #[test]
    fn today_input_request_round_trips() {
        let message = FromWindow::Request(61, Box::new(WindowRequest::TodayInput));
        let encoded = serde_json::to_string(&message).unwrap();
        let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
        assert!(
            matches!(decoded, FromWindow::Request(61, request) if matches!(*request, WindowRequest::TodayInput))
        );
    }

    #[test]
    fn companion_status_request_and_reply_round_trip() {
        let message = FromWindow::Request(51, Box::new(WindowRequest::CompanionStatus));
        let encoded = serde_json::to_string(&message).unwrap();
        let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
        assert!(
            matches!(decoded, FromWindow::Request(51, request) if matches!(*request, WindowRequest::CompanionStatus))
        );
        let status = model::views::companion::CompanionStatusView {
            enabled: true,
            state: Some("thinking".into()),
            slot: Some("evening".into()),
            days_together: 100,
            special: Some("milestone:100".into()),
            milestone: true,
        };
        let reply = ToWindow::answer(52, Ok(Reply::CompanionStatus(status.clone())));
        let encoded = serde_json::to_string(&reply).unwrap();
        let decoded: ToWindow = serde_json::from_str(&encoded).unwrap();
        assert!(
            matches!(&decoded, ToWindow::Answer(52, Ok(boxed)) if matches!(&**boxed, Reply::CompanionStatus(value) if value == &status))
        );
    }

    #[test]
    fn timed_pause_request_round_trips() {
        for duration in [
            None,
            Some(model::pause_schedule::PauseDuration::ThirtyMinutes),
            Some(model::pause_schedule::PauseDuration::OneHour),
            Some(model::pause_schedule::PauseDuration::UntilTomorrow),
        ] {
            let message = FromWindow::Request(41, Box::new(WindowRequest::PauseFor(duration)));
            let encoded = serde_json::to_string(&message).unwrap();
            let decoded: FromWindow = serde_json::from_str(&encoded).unwrap();
            assert!(
                matches!(decoded, FromWindow::Request(41, request) if matches!(*request, WindowRequest::PauseFor(value) if value == duration))
            );
        }
    }

    #[test]
    fn typed_response_round_trips_over_an_operating_system_pipe() {
        let (input, output) = std::io::pipe().unwrap();
        let messages = writer(output).unwrap();
        messages
            .send(ToWindow::answer(42, Ok(Reply::Zoom(6.0))))
            .unwrap();
        drop(messages);
        let mut received = Vec::new();
        read_messages(handshake(input).unwrap(), |message| {
            received.push(message);
            true
        })
        .unwrap();
        assert!(matches!(
            received.as_slice(),
            [ToWindow::Answer(42, Ok(reply))] if matches!(**reply, Reply::Zoom(6.0))
        ));
        assert!(<model::DaySummary>::from_reply(Reply::Zoom(6.0)).is_err());
    }
}
