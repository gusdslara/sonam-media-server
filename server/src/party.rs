//! "Assistir junto": rooms where play, pause, seek and speed are shared.
//!
//! The server is the authority. Clients send what the person did; the server
//! updates the room and sends everyone the new state stamped with its own
//! clock (`server_time`, ms). Each client measures its offset to that clock
//! with `ping` and corrects drift locally. Rooms live in memory: they are for
//! a session, not data to keep.
//!
//! Every participant needs permission for the room's file (`media_one`, the
//! same rule as the library), checked when joining.
use crate::{ApiResult, AppState, User, authenticate, error, media_one};
use axum::{
    Json,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::broadcast;

/// A room with nobody in it is closed after this.
const IDLE: Duration = Duration::from_secs(10 * 60);
const MAX_ROOMS: usize = 200;
const MAX_MEMBERS: usize = 30;
/// Unambiguous letters and digits for codes read aloud or typed on a TV.
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

fn ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

#[derive(Clone, Serialize, Debug, PartialEq)]
pub(crate) struct PlayState {
    pub paused: bool,
    /// Seconds into the file at `updated`.
    pub position: f64,
    pub rate: f64,
    /// Server clock (ms) when `position` was true.
    pub updated: f64,
    /// Name of who made the last change.
    pub by: String,
}

impl PlayState {
    /// Where playback is now, by the server's clock.
    pub fn now(&self, at: f64) -> f64 {
        if self.paused {
            self.position
        } else {
            self.position + ((at - self.updated) / 1000.0).max(0.0) * self.rate
        }
    }
}

pub(crate) struct Room {
    pub media_id: String,
    pub media_name: String,
    pub state: PlayState,
    pub members: HashMap<u64, String>,
    pub empty_since: Option<std::time::Instant>,
    pub tx: broadcast::Sender<String>,
}

#[derive(Default)]
pub struct Rooms {
    rooms: HashMap<String, Room>,
    next_member: u64,
}

pub(crate) type Shared = Arc<Mutex<Rooms>>;

#[derive(Deserialize, Debug, PartialEq)]
#[serde(tag = "t", rename_all = "lowercase")]
pub(crate) enum Command {
    Play { position: f64 },
    Pause { position: f64 },
    Seek { position: f64 },
    Rate { rate: f64 },
    Ping { id: u64 },
}

/// Applies a command to the room state; `None` for invalid values or pings.
pub(crate) fn apply(state: &PlayState, cmd: &Command, by: &str, at: f64) -> Option<PlayState> {
    let valid = |p: f64| p.is_finite() && (0.0..=7.0 * 86400.0).contains(&p);
    let mut next = state.clone();
    match *cmd {
        Command::Play { position } if valid(position) => {
            next.paused = false;
            next.position = position;
        }
        Command::Pause { position } if valid(position) => {
            next.paused = true;
            next.position = position;
        }
        Command::Seek { position } if valid(position) => {
            next.position = position;
        }
        Command::Rate { rate } if rate.is_finite() && (0.25..=3.0).contains(&rate) => {
            next.position = state.now(at);
            next.rate = rate;
        }
        _ => return None,
    }
    next.updated = at;
    next.by = by.to_string();
    Some(next)
}

fn state_message(room: &Room) -> String {
    let mut names: Vec<&str> = room.members.values().map(String::as_str).collect();
    names.sort();
    names.dedup();
    serde_json::json!({
        "t": "state",
        "paused": room.state.paused,
        "position": room.state.position,
        "rate": room.state.rate,
        "updated": room.state.updated,
        "server_time": ms(),
        "by": room.state.by,
        "members": room.members.len(),
        "names": names,
    })
    .to_string()
}

fn sweep(rooms: &mut Rooms) {
    rooms
        .rooms
        .retain(|_, r| r.empty_since.is_none_or(|t| t.elapsed() < IDLE));
}

fn new_code(rooms: &Rooms) -> String {
    let mut rng = rand::thread_rng();
    loop {
        let code: String = (0..6)
            .map(|_| ALPHABET[rng.gen_range(0..ALPHABET.len())] as char)
            .collect();
        if !rooms.rooms.contains_key(&code) {
            return code;
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct NewParty {
    media_id: String,
    #[serde(default)]
    position: f64,
}

pub(crate) async fn create(
    State(s): State<AppState>,
    h: HeaderMap,
    Json(p): Json<NewParty>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    let m = media_one(&s, &u, &p.media_id)?;
    if m.kind == "photo" {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "Assistir junto funciona com vídeos e músicas",
        ));
    }
    let mut rooms = s.party.lock().unwrap();
    sweep(&mut rooms);
    if rooms.rooms.len() >= MAX_ROOMS {
        return Err(error(
            StatusCode::TOO_MANY_REQUESTS,
            "Muitas salas abertas. Tente de novo em alguns minutos",
        ));
    }
    let code = new_code(&rooms);
    let (tx, _) = broadcast::channel(64);
    let position = if p.position.is_finite() && p.position >= 0.0 {
        p.position
    } else {
        0.0
    };
    rooms.rooms.insert(
        code.clone(),
        Room {
            media_id: m.id.clone(),
            media_name: m.name.clone(),
            state: PlayState {
                paused: true,
                position,
                rate: 1.0,
                updated: ms(),
                by: u.name.clone(),
            },
            members: HashMap::new(),
            // Closed if nobody joins (not even the creator).
            empty_since: Some(std::time::Instant::now()),
            tx,
        },
    );
    Ok(Json(serde_json::json!({ "code": code, "media_id": m.id })))
}

fn normalize(code: &str) -> String {
    code.trim().to_uppercase()
}

/// Room info for the join screen; checks the file permission too.
pub(crate) async fn info(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(code): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let u = authenticate(&s, &h)?;
    let (media_id, name, members) = {
        let rooms = s.party.lock().unwrap();
        let r = rooms.rooms.get(&normalize(&code)).ok_or(error(
            StatusCode::NOT_FOUND,
            "Sala não encontrada ou encerrada",
        ))?;
        (r.media_id.clone(), r.media_name.clone(), r.members.len())
    };
    let m = media_one(&s, &u, &media_id).map_err(|_| {
        error(
            StatusCode::FORBIDDEN,
            "Seu perfil não tem acesso a este arquivo",
        )
    })?;
    Ok(Json(
        serde_json::json!({ "code": normalize(&code), "media": m, "name": name, "members": members }),
    ))
}

pub(crate) async fn ws(
    State(s): State<AppState>,
    h: HeaderMap,
    Path(code): Path<String>,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    let u = authenticate(&s, &h)?;
    let code = normalize(&code);
    let media_id = {
        let rooms = s.party.lock().unwrap();
        let r = rooms.rooms.get(&code).ok_or(error(
            StatusCode::NOT_FOUND,
            "Sala não encontrada ou encerrada",
        ))?;
        if r.members.len() >= MAX_MEMBERS {
            return Err(error(StatusCode::TOO_MANY_REQUESTS, "A sala está cheia"));
        }
        r.media_id.clone()
    };
    media_one(&s, &u, &media_id).map_err(|_| {
        error(
            StatusCode::FORBIDDEN,
            "Seu perfil não tem acesso a este arquivo",
        )
    })?;
    Ok(upgrade
        .max_message_size(4096)
        .on_upgrade(move |socket| session(s, u, code, socket)))
}

async fn session(s: AppState, u: User, code: String, mut socket: WebSocket) {
    let joined = {
        let mut rooms = s.party.lock().unwrap();
        rooms.next_member += 1;
        let member = rooms.next_member;
        match rooms.rooms.get_mut(&code) {
            Some(room) => {
                room.members.insert(member, u.name.clone());
                room.empty_since = None;
                let hello = state_message(room);
                // Tell the others first; this socket gets `hello` directly.
                let _ = room.tx.send(hello.clone());
                let rx = room.tx.subscribe();
                Some((member, rx, hello))
            }
            None => None,
        }
    };
    let Some((member, mut rx, hello)) = joined else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let _ = socket.send(Message::Text(hello.into())).await;
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                let Some(Ok(msg)) = incoming else { break };
                let Message::Text(text) = msg else {
                    if matches!(msg, Message::Close(_)) { break }
                    continue;
                };
                let Ok(cmd) = serde_json::from_str::<Command>(&text) else { continue };
                if let Command::Ping { id } = cmd {
                    let pong = serde_json::json!({"t":"pong","id":id,"server_time":ms()}).to_string();
                    if socket.send(Message::Text(pong.into())).await.is_err() { break }
                    continue;
                }
                let mut rooms = s.party.lock().unwrap();
                if let Some(room) = rooms.rooms.get_mut(&code) {
                    if let Some(next) = apply(&room.state, &cmd, &u.name, ms()) {
                        room.state = next;
                        let _ = room.tx.send(state_message(room));
                    }
                }
            }
            out = rx.recv() => {
                match out {
                    Ok(text) => if socket.send(Message::Text(text.into())).await.is_err() { break },
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }
    let mut rooms = s.party.lock().unwrap();
    if let Some(room) = rooms.rooms.get_mut(&code) {
        room.members.remove(&member);
        if room.members.is_empty() {
            room.empty_since = Some(std::time::Instant::now());
        } else {
            let _ = room.tx.send(state_message(room));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> PlayState {
        PlayState {
            paused: true,
            position: 10.0,
            rate: 1.0,
            updated: 1000.0,
            by: "a".into(),
        }
    }

    #[test]
    fn position_advances_only_while_playing() {
        let mut s = st();
        assert_eq!(s.now(5000.0), 10.0);
        s.paused = false;
        assert_eq!(s.now(5000.0), 14.0);
        s.rate = 2.0;
        assert_eq!(s.now(2000.0), 12.0);
    }

    #[test]
    fn commands_update_the_state() {
        let s = apply(&st(), &Command::Play { position: 20.0 }, "b", 3000.0).unwrap();
        assert!(!s.paused);
        assert_eq!((s.position, s.updated, s.by.as_str()), (20.0, 3000.0, "b"));
        let s = apply(&s, &Command::Rate { rate: 2.0 }, "b", 5000.0).unwrap();
        assert_eq!(
            (s.position, s.rate),
            (22.0, 2.0),
            "rate change keeps the position"
        );
        let s = apply(&s, &Command::Pause { position: 30.0 }, "c", 9000.0).unwrap();
        assert!(s.paused);
        assert_eq!(s.now(99999.0), 30.0);
    }

    #[test]
    fn invalid_values_are_ignored() {
        assert!(apply(&st(), &Command::Seek { position: f64::NAN }, "x", 0.0).is_none());
        assert!(apply(&st(), &Command::Seek { position: -1.0 }, "x", 0.0).is_none());
        assert!(apply(&st(), &Command::Rate { rate: 50.0 }, "x", 0.0).is_none());
        assert!(apply(&st(), &Command::Ping { id: 1 }, "x", 0.0).is_none());
    }

    #[test]
    fn parses_client_messages() {
        let c: Command = serde_json::from_str(r#"{"t":"seek","position":42.5}"#).unwrap();
        assert_eq!(c, Command::Seek { position: 42.5 });
    }
}
