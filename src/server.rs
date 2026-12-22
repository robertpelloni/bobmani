use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::{Html, IntoResponse, Json},
    routing::{get, post},
    Router,
};
use std::sync::Arc;
use tokio::sync::watch;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use crate::arrowvortex::load_sm::parse_sm_content;
use crate::beatoraja::score_data::ScoreData;
use crate::ddc::extract_feats::MelExtractor;
use crate::ddc_onset::util::{find_peaks, threshold_peaks};
use crate::ffr_diff_model::features::{HorizontalDensity, OrderedFloat, PatternDetector, StreamDetector};

/// Supported incoming WebSocket requests from the frontend or test clients
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", content = "payload")]
pub enum WsRequest {
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "status")]
    GetStatus,
    #[serde(rename = "parse_sm")]
    ParseSm { content: String },
    #[serde(rename = "analyze_density")]
    AnalyzeDensity { chart_notes: Vec<(f64, String)> },
    #[serde(rename = "extract_audio_features")]
    ExtractAudioFeatures { samples: Vec<f32> },
    #[serde(rename = "detect_onsets")]
    DetectOnsets {
        onset_salience: Vec<f32>,
        threshold: f32,
    },
    #[serde(rename = "predict_placement")]
    PredictPlacement {
        onset_salience: Vec<f32>,
        threshold: f32,
    },
    #[serde(rename = "calculate_ex_score")]
    CalculateExScore {
        epg: i32,
        lpg: i32,
        egr: i32,
        lgr: i32,
        notes: i32,
    },
}

/// Outgoing responses sent over WebSocket to clients
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data")]
pub enum WsResponse {
    #[serde(rename = "pong")]
    Pong { timestamp: u64 },
    #[serde(rename = "status")]
    Status {
        version: String,
        healthy: bool,
        submodules: Vec<String>,
    },
    #[serde(rename = "sm_metadata")]
    SmMetadata {
        title: String,
        artist: String,
        charts_count: usize,
    },
    #[serde(rename = "density_analysis")]
    DensityAnalysis {
        nps: f64,
        length: f64,
        stream_percentage: f64,
        jack_percentage: f64,
    },
    #[serde(rename = "audio_features")]
    AudioFeatures {
        frames_count: usize,
        bands: usize,
        channels: usize,
    },
    #[serde(rename = "onset_detections")]
    OnsetDetections {
        peaks: Vec<usize>,
        filtered_peaks: Vec<usize>,
        total_frames: usize,
    },
    #[serde(rename = "placement_prediction")]
    PlacementPrediction {
        placements: Vec<usize>,
        total_frames: usize,
        model_loaded: bool,
        source: String,
    },
    #[serde(rename = "score_analysis")]
    ScoreAnalysis {
        ex_score: i32,
        max_ex_score: i32,
        accuracy_rate: f64,
        is_valid: bool,
    },
    #[serde(rename = "error")]
    Error { message: String },
}

/// Placement decision shared by the WebSocket handler: ONNX inference when
/// a model file exists (scores >= threshold become placements), else the
/// labelled heuristic. Returns (placements, model_loaded, source).
pub fn placement_for(onset_salience: &[f32], threshold: f32) -> (Vec<usize>, bool, String) {
    placement_with_model(
        onset_salience,
        threshold,
        crate::ddc_onset::cnn::default_model_path(),
    )
}

/// Same as `placement_for` but with an explicit model path (used by tests so
/// they never depend on files in the working directory or env vars).
pub fn placement_with_model(
    onset_salience: &[f32],
    threshold: f32,
    model_path: Option<std::path::PathBuf>,
) -> (Vec<usize>, bool, String) {
    use crate::ddc_onset::cnn::{heuristic_placements, PlacementCNN};
    if let Some(path) = model_path {
        if let Ok(cnn) = PlacementCNN::new(&path.to_string_lossy()) {
            if let Ok(scores) = cnn.predict_salience(onset_salience) {
                let placements = scores
                    .iter()
                    .enumerate()
                    .filter(|&(_, &s)| s >= threshold)
                    .map(|(i, _)| i)
                    .collect();
                return (placements, true, "onnx".to_string());
            }
        }
        return (
            heuristic_placements(onset_salience, threshold),
            false,
            "onset_heuristic_model_error".to_string(),
        );
    }
    (
        heuristic_placements(onset_salience, threshold),
        false,
        "onset_heuristic_no_model".to_string(),
    )
}

/// Dispatches an incoming text message and returns the serialized JSON response
pub fn process_message(text: &str) -> String {
    match serde_json::from_str::<WsRequest>(text) {
        Ok(WsRequest::Ping) => {
            let res = WsResponse::Pong {
                timestamp: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::GetStatus) => {
            let res = WsResponse::Status {
                version: env!("CARGO_PKG_VERSION").to_string(),
                healthy: true,
                // Why all 13: must match root .gitmodules + /fleet, otherwise
                // the dashboard fleet card and status disagree (was 7).
                submodules: vec![
                    "Simply-Love-SM5".to_string(),
                    "arrowvortex".to_string(),
                    "beatoraja".to_string(),
                    "bobmania".to_string(),
                    "ddc".to_string(),
                    "ddc_onset".to_string(),
                    "ffr-difficulty-model".to_string(),
                    "hymnmania".to_string(),
                    "itgmania".to_string(),
                    "ksm-v2".to_string(),
                    "leraine-studio".to_string(),
                    "linthesia".to_string(),
                    "pianogame".to_string(),
                ],
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::ParseSm { content }) => {
            let sim = parse_sm_content(&content);
            let charts_count = if !sim.charts.is_empty() {
                sim.charts.len()
            } else {
                content.split("#NOTES:").count().saturating_sub(1)
            };
            let res = WsResponse::SmMetadata {
                title: sim.title,
                artist: sim.artist,
                charts_count,
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::AnalyzeDensity { chart_notes }) => {
            let mut chart = BTreeMap::new();
            for (time, row) in chart_notes {
                chart.insert(OrderedFloat(time), row);
            }

            let hd = HorizontalDensity::new(1.0).compute(&chart);
            let sd = StreamDetector::new(0.3).compute(&chart);
            let pd = PatternDetector::new(0.2).compute(&chart);

            let res = WsResponse::DensityAnalysis {
                nps: hd.get("nps").copied().unwrap_or(0.0),
                length: hd.get("length").copied().unwrap_or(0.0),
                stream_percentage: sd.get("stream_percentage").copied().unwrap_or(0.0),
                jack_percentage: pd.get("jack_percentage").copied().unwrap_or(0.0),
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::ExtractAudioFeatures { samples }) => {
            let extractor = MelExtractor::new(None);
            let features = extractor.extract(&samples);
            let frames_count = features.len();
            let bands = if !features.is_empty() { features[0].len() } else { 0 };
            let channels = if !features.is_empty() && !features[0].is_empty() {
                features[0][0].len()
            } else {
                0
            };

            let res = WsResponse::AudioFeatures {
                frames_count,
                bands,
                channels,
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::DetectOnsets { onset_salience, threshold }) => {
            let total_frames = onset_salience.len();
            let peaks = find_peaks(&onset_salience);
            let filtered_peaks = threshold_peaks(&onset_salience, &peaks, threshold);

            let res = WsResponse::OnsetDetections {
                peaks,
                filtered_peaks,
                total_frames,
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::PredictPlacement { onset_salience, threshold }) => {
            // Real ONNX path when a model file is present; otherwise the
            // labelled onset heuristic. `source` always says which ran.
            let total_frames = onset_salience.len();
            let (placements, model_loaded, source) = placement_for(&onset_salience, threshold);
            let res = WsResponse::PlacementPrediction {
                placements,
                total_frames,
                model_loaded,
                source,
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Ok(WsRequest::CalculateExScore { epg, lpg, egr, lgr, notes }) => {
            let mut score = ScoreData::new();
            score.epg = epg;
            score.lpg = lpg;
            score.egr = egr;
            score.lgr = lgr;
            score.notes = notes;
            score.passnotes = (epg + lpg + egr + lgr).min(notes);

            let ex_score = score.get_exscore();
            let max_ex_score = notes.max(0) * 2;
            let accuracy_rate = if max_ex_score > 0 {
                (ex_score as f64) / (max_ex_score as f64)
            } else {
                0.0
            };
            let is_valid = score.validate();

            let res = WsResponse::ScoreAnalysis {
                ex_score,
                max_ex_score,
                accuracy_rate,
                is_valid,
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
        Err(e) => {
            let res = WsResponse::Error {
                message: format!("Invalid request payload: {}", e),
            };
            serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string())
        }
    }
}

/// Embedded single-page dashboard: every WsRequest action has a labelled
/// form with tooltips on this one page (no subpages). Highest-value chart
/// tools first, then audio/onset, then fleet/tray/ops.
const DASHBOARD_HTML: &str = include_str!("dashboard.html");

async fn dashboard_handler() -> Html<&'static str> {
    Html(DASHBOARD_HTML)
}

async fn health_handler() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "ok": true,
        "service": "bobmani",
        "version": env!("CARGO_PKG_VERSION"),
        "websocket": "/ws",
        "dashboard": "/",
        "shutdown": "POST /shutdown",
        "actions": ["ping","status","parse_sm","analyze_density","extract_audio_features","detect_onsets","calculate_ex_score","predict_placement"]
    }))
}

/// Shared state: flipping this watch flag gracefully stops the server.
/// Set by POST /shutdown (the dashboard Quit button) or by Ctrl-C.
#[derive(Clone)]
pub struct AppState {
    shutdown: watch::Sender<bool>,
}

/// One parsed line of `git submodule status`:
/// prefix ' ' = at recorded commit, '+' = different commit checked out,
/// '-' = not initialised, 'U' = merge conflict.
#[derive(Debug, PartialEq)]
pub struct FleetEntry {
    pub name: String,
    pub commit: String,
    pub state: String,
}

pub fn parse_submodule_status(text: &str) -> Vec<FleetEntry> {
    text.lines()
        .filter_map(|line| {
            let mut chars = line.chars();
            let prefix = chars.next()?;
            let rest: String = chars.collect();
            let mut parts = rest.split_whitespace();
            let commit = parts.next()?.to_string();
            let name = parts.next()?.to_string();
            let state = match prefix {
                '+' => "different-commit",
                '-' => "not-initialised",
                'U' => "conflict",
                _ => "at-recorded-commit",
            };
            Some(FleetEntry { name, commit, state: state.to_string() })
        })
        .collect()
}

/// Parses the submodule lines of root `git status --porcelain` into
/// name -> content state. Porcelain submodule codes: second column
/// 'M' = new commits, 'm' = modified content, '?' = untracked content.
/// Why not `git -C <sub> status` per submodule: that timed out live —
/// the game-engine trees are huge. Two git calls total keeps /fleet fast.
pub fn parse_root_submodule_dirty(text: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for line in text.lines() {
        let bytes: Vec<char> = line.chars().collect();
        if bytes.len() < 4 {
            continue;
        }
        let code = bytes[1];
        let name = line[3..].trim().trim_matches('"').to_string();
        let state = match code {
            'M' => "new-commits",
            'm' => "modified-content",
            '?' => "untracked-content",
            ' ' => continue,
            _ => continue,
        };
        map.insert(name, state.to_string());
    }
    map
}

fn git_stdout(args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default()
}

/// Parses `git ls-files -s` gitlink entries (mode 160000) into fleet
/// entries at their recorded commits. Instant — unlike `git submodule
/// status`, which took ~16s on this tree (measured) and timed /fleet out.
pub fn parse_ls_files_gitlinks(text: &str) -> Vec<FleetEntry> {
    text.lines()
        .filter_map(|line| {
            let (meta, name) = line.split_once('\t')?;
            let mut parts = meta.split_whitespace();
            if parts.next()? != "160000" {
                return None;
            }
            Some(FleetEntry {
                name: name.trim().to_string(),
                commit: parts.next()?.to_string(),
                state: "at-recorded-commit".to_string(),
            })
        })
        .collect()
}

/// Live fleet view: recorded commit (index gitlinks) + content state
/// (`git status --ignore-submodules=dirty`, ~1s measured vs ~19s full).
/// Trade-off: modified-content inside a submodule at the same commit is
/// not shown (dirty mode) — new commits and untracked pointers still are.
/// The dashboard used to show a static "loaded" list; this is the honest,
/// fast version.
async fn fleet_handler() -> Json<serde_json::Value> {
    let entries = tokio::task::spawn_blocking(|| {
        let subs = parse_ls_files_gitlinks(&git_stdout(&["ls-files", "-s"]));
        let dirty = parse_root_submodule_dirty(&git_stdout(&[
            "status",
            "--porcelain",
            "--ignore-submodules=dirty",
        ]));
        subs.into_iter()
            .map(|e| {
                let content = dirty.get(&e.name).cloned();
                serde_json::json!({
                    "name": e.name,
                    "commit": e.commit.chars().take(7).collect::<String>(),
                    "state": e.state,
                    "content": content,
                    "dirty": content.is_some(),
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    Json(serde_json::json!({"submodules": entries}))
}

async fn shutdown_handler(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    // Why a graceful flag instead of process::exit: in-flight WebSocket
    // replies finish and the listener closes cleanly, so clients see a
    // proper close instead of a dropped connection.
    let _ = state.shutdown.send(true);
    Json(serde_json::json!({"ok": true, "shutting_down": true}))
}

pub async fn run_server() {
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let state = Arc::new(AppState { shutdown: shutdown_tx });
    let app = Router::new()
        .route("/", get(dashboard_handler))
        .route("/health", get(health_handler))
        .route("/shutdown", post(shutdown_handler))
        .route("/fleet", get(fleet_handler))
        .route("/ws", get(ws_handler))
        .with_state(state);

    let addr = SocketAddr::from(([127, 0, 0, 1], 3000));
    // Why not unwrap: a second instance (or another local server) holding
    // port 3000 used to panic with a raw AddrInUse backtrace. Report the
    // conflict plainly and exit — the first instance keeps serving.
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot start: {addr} is unavailable ({e}). Another bobmani instance may already be running — check http://127.0.0.1:3000/health");
            return;
        }
    };
    println!("listening on {}", addr);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => println!("Ctrl-C received, shutting down"),
                _ = async { let _ = shutdown_rx.changed().await; } => println!("/shutdown requested, shutting down"),
            }
        })
        .await
        .unwrap();
    println!("server stopped cleanly");
}

async fn ws_handler(ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.on_upgrade(handle_socket)
}

async fn handle_socket(mut socket: WebSocket) {
    while let Some(msg) = socket.recv().await {
        match msg {
            Ok(Message::Text(text)) => {
                let response = process_message(&text);
                if socket.send(Message::Text(response.into())).await.is_err() {
                    println!("client disconnected");
                    return;
                }
            }
            Ok(Message::Close(_)) => {
                println!("client closed connection");
                return;
            }
            Ok(_) => {}
            Err(_) => {
                println!("socket error / client disconnected");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_process_ping() {
        let req = r#"{"action":"ping"}"#;
        let res_str = process_message(req);
        assert!(res_str.contains(r#""type":"pong""#));
    }

    #[test]
    fn test_process_status() {
        let req = r#"{"action":"status"}"#;
        let res_str = process_message(req);
        let expected_ver = format!(r#""version":"{}""#, env!("CARGO_PKG_VERSION"));
        assert!(res_str.contains(&expected_ver));
        assert!(res_str.contains(r#""healthy":true"#));
        assert!(res_str.contains("arrowvortex"));
    }

    #[test]
    fn test_process_parse_sm() {
        let req = "{\"action\":\"parse_sm\",\"payload\":{\"content\":\"#TITLE:Test Track;#ARTIST:Jules;#NOTES:1000;\"}}";
        let res_str = process_message(req);
        assert!(res_str.contains(r#""title":"Test Track""#));
        assert!(res_str.contains(r#""artist":"Jules""#));
        assert!(res_str.contains(r#""charts_count":1"#));
    }

    #[test]
    fn test_process_analyze_density() {
        let req = serde_json::json!({
            "action": "analyze_density",
            "payload": {
                "chart_notes": [
                    [0.0, "1000"],
                    [0.2, "0100"],
                    [0.4, "0010"],
                    [0.6, "0001"],
                    [0.8, "1000"]
                ]
            }
        }).to_string();

        let res_str = process_message(&req);
        assert!(res_str.contains(r#""type":"density_analysis""#));
        assert!(res_str.contains(r#""stream_percentage""#));
        assert!(res_str.contains(r#""jack_percentage""#));
    }

    #[test]
    fn test_process_extract_audio_features() {
        let samples = vec![0.1f32; 1024];
        let req = serde_json::json!({
            "action": "extract_audio_features",
            "payload": {
                "samples": samples
            }
        }).to_string();

        let res_str = process_message(&req);
        assert!(res_str.contains(r#""type":"audio_features""#));
        assert!(res_str.contains(r#""frames_count":2"#));
        assert!(res_str.contains(r#""bands":80"#));
        assert!(res_str.contains(r#""channels":3"#));
    }

    #[test]
    fn test_process_detect_onsets() {
        let salience = vec![0.0, 0.1, 0.9, 0.2, 0.0, 0.8, 0.1, 0.0];
        let req = serde_json::json!({
            "action": "detect_onsets",
            "payload": {
                "onset_salience": salience,
                "threshold": 0.5
            }
        }).to_string();

        let res_str = process_message(&req);
        assert!(res_str.contains(r#""type":"onset_detections""#));
        assert!(res_str.contains(r#""total_frames":8"#));
        assert!(res_str.contains(r#""peaks""#));
        assert!(res_str.contains(r#""filtered_peaks""#));
    }

    #[test]
    fn test_process_calculate_exscore() {
        let req = serde_json::json!({
            "action": "calculate_ex_score",
            "payload": {
                "epg": 50,
                "lpg": 50,
                "egr": 10,
                "lgr": 10,
                "notes": 120
            }
        }).to_string();

        let res_str = process_message(&req);
        assert!(res_str.contains(r#""type":"score_analysis""#));
        assert!(res_str.contains(r#""ex_score":220"#)); // (50+50)*2 + 10 + 10 = 220
        assert!(res_str.contains(r#""max_ex_score":240"#)); // 120 * 2 = 240
        assert!(res_str.contains(r#""is_valid":true"#));
    }

    #[test]
    fn test_dashboard_covers_all_actions() {
        for needle in [
            "parse_sm", "analyze_density", "calculate_ex_score", "detect_onsets",
            "extract_audio_features", "predict_placement", "System tray",
        ] {
            assert!(DASHBOARD_HTML.contains(needle), "dashboard missing {needle}");
        }
        assert!(DASHBOARD_HTML.contains("data-send=\"parse\""));
        assert!(DASHBOARD_HTML.contains("data-send=\"density\""));
        assert!(DASHBOARD_HTML.contains("data-send=\"score\""));
        assert!(DASHBOARD_HTML.contains("data-send=\"onsets\""));
        assert!(DASHBOARD_HTML.contains("data-send=\"audio\""));
        assert!(DASHBOARD_HTML.contains("All dashboards, one home"));
        assert!(DASHBOARD_HTML.contains("Quit this server"));
        assert!(DASHBOARD_HTML.contains("/shutdown"));
        assert!(DASHBOARD_HTML.contains("id=\"chart\""));
        assert!(DASHBOARD_HTML.contains("drawChart"));
    }

    #[test]
    fn test_process_predict_placement_no_model() {
        // No model ships with the repo: must be the labelled heuristic path.
        let req = serde_json::json!({
            "action": "predict_placement",
            "payload": {"onset_salience": [0.0,0.1,0.9,0.2,0.0,0.8,0.1,0.0], "threshold": 0.5}
        }).to_string();
        let res_str = process_message(&req);
        assert!(res_str.contains(r#""type":"placement_prediction""#), "{res_str}");
        assert!(res_str.contains(r#""placements":[2,5]"#), "{res_str}");
        assert!(res_str.contains(r#""model_loaded":false"#), "{res_str}");
        assert!(res_str.contains("heuristic"), "{res_str}");
    }

    #[test]
    fn test_placement_with_real_onnx_fixture() {
        // Real tract-ONNX inference against the committed Relu fixture:
        // decreasing salience distinguishes model output (all >= threshold)
        // from heuristic peaks (only the first frame is a peak).
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/placement_identity.onnx");
        assert!(fixture.exists(), "fixture missing: {fixture:?}");
        let (placements, model_loaded, source) =
            placement_with_model(&[0.9, 0.8, 0.7], 0.5, Some(fixture));
        assert!(model_loaded, "source={source}");
        assert_eq!(source, "onnx");
        assert_eq!(placements, vec![0, 1, 2]);
    }

    #[test]
    fn test_parse_submodule_status_states() {
        let text = " 06a56f5f Simply-Love-SM5 (v1)\n+51c813b4 bobmania (v2)\n-abcdef00 ddc\nU1234567 hymnmania\n";
        let v = parse_submodule_status(text);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0].state, "at-recorded-commit");
        assert_eq!(v[1].state, "different-commit");
        assert_eq!(v[1].name, "bobmania");
        assert_eq!(v[2].state, "not-initialised");
        assert_eq!(v[3].state, "conflict");
        assert!(parse_submodule_status("").is_empty());
    }

    #[test]
    fn test_parse_ls_files_gitlinks() {
        let text = "100644 abc123 0\tCargo.toml\n160000 51c813b4be61 0\tbobmania\n160000 06a56f5f5881 0\tSimply-Love-SM5\n";
        let v = parse_ls_files_gitlinks(text);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "bobmania");
        assert_eq!(v[0].commit, "51c813b4be61");
        assert_eq!(v[0].state, "at-recorded-commit");
    }

    #[test]
    fn test_parse_root_submodule_dirty() {
        let text = " M bobmania\n m arrowvortex\n ? ddc\nM  staged.rs\n?? new.txt\n";
        let m = parse_root_submodule_dirty(text);
        assert_eq!(m.get("bobmania").map(|s| s.as_str()), Some("new-commits"));
        assert_eq!(m.get("arrowvortex").map(|s| s.as_str()), Some("modified-content"));
        assert_eq!(m.get("ddc").map(|s| s.as_str()), Some("untracked-content"));
        assert!(!m.contains_key("staged.rs")); // staged-only file, not a submodule line we track
    }

    #[test]
    fn test_process_edge_inputs_do_not_panic() {
        // Boundary inputs from the live edge probe: every one must return a
        // typed response, never panic or hang the connection handler.
        for req in [
            r#"{"action":"analyze_density","payload":{"chart_notes":[]}}"#,
            r#"{"action":"predict_placement","payload":{"onset_salience":[],"threshold":0.5}}"#,
            r#"{"action":"calculate_ex_score","payload":{"epg":0,"lpg":0,"egr":0,"lgr":0,"notes":0}}"#,
            r#"{"action":"detect_onsets","payload":{"onset_salience":[0.5,0.9,0.5],"threshold":-1.0}}"#,
            r#"{"action":"parse_sm","payload":{"content":""}}"#,
            r#"{"action":"extract_audio_features","payload":{"samples":[]}}"#,
            r#"{"action":"nope"}"#,
        ] {
            let res = process_message(req);
            assert!(res.contains("\"type\":"), "no typed response for {req}: {res}");
        }
        let zero = process_message(
            r#"{"action":"calculate_ex_score","payload":{"epg":0,"lpg":0,"egr":0,"lgr":0,"notes":0}}"#,
        );
        assert!(zero.contains("\"ex_score\":0"), "{zero}");
        assert!(zero.contains("\"accuracy_rate\":0.0"), "{zero}");
    }

    #[test]
    fn test_process_invalid_json() {
        let req = "invalid json";
        let res_str = process_message(req);
        assert!(res_str.contains(r#""type":"error""#));
    }
}
