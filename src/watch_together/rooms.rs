use std::{
    collections::{BTreeMap, HashMap},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    App,
    error::{Error, Result},
};

const ROOM_STALE_MS: u64 = 1_800_000;
const PARTICIPANT_STALE_MS: u64 = 300_000;
const PAUSE_ALERT_MS: u64 = 20_000;
const MAX_ROOMS: usize = 64;
const MAX_PARTICIPANTS_PER_ROOM: usize = 64;
const MAX_MINED_EVENTS_PER_ROOM: usize = 200;
const MAX_MINED_BYTES_PER_ROOM: usize = 128 * 1024 * 1024;

const PIN_ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
fn default_rate() -> f64 {
    1.0
}

fn generate_pin_code() -> String {
    let mut rng = rand::rng();
    (0..6)
        .map(|_| {
            let idx = rng.random_range(0..PIN_ALPHABET.len());
            PIN_ALPHABET[idx] as char
        })
        .collect()
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct HealthResponse {
    ok: bool,
    service: String,
    active_rooms: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RoomSummary {
    room_id: String,
    host_client_id: String,
    host_name: String,
    torrent_title: String,
    #[serde(default)]
    anime_title: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
    info_hash: String,
    file_id: usize,
    file_name: String,
    position_sec: f64,
    duration_sec: f64,
    is_playing: bool,
    has_pin: bool,
    participant_count: usize,
    updated_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CreateRoomRequest {
    #[serde(default)]
    room_id: Option<String>,
    host_client_id: String,
    #[serde(default)]
    host_name: String,
    torrent_title: String,
    #[serde(default)]
    anime_title: Option<String>,
    #[serde(default)]
    cover_url: Option<String>,
    magnet_or_url: String,
    info_hash: String,
    file_id: usize,
    file_name: String,
    #[serde(default)]
    position_sec: f64,
    #[serde(default)]
    duration_sec: f64,
    #[serde(default)]
    is_playing: bool,
    #[serde(default = "default_rate")]
    playback_rate: f64,
    #[serde(default)]
    subtitle_track: Option<String>,
    #[serde(default)]
    subtitle_track_data: Option<Value>,
    #[serde(default)]
    subtitle_offset_ms: i64,
    #[serde(default)]
    secondary_subtitle_track: Option<String>,
    #[serde(default)]
    secondary_subtitle_track_data: Option<Value>,
    #[serde(default)]
    secondary_subtitle_offset_ms: i64,
    #[serde(default)]
    use_pin: bool,
    #[serde(default)]
    regenerate_pin: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CreateRoomResponse {
    room_id: String,
    has_pin: bool,
    pin_code: Option<String>,
    room: RoomSummary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct JoinRoomRequest {
    client_id: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    pin_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct JoinRoomResponse {
    room_id: String,
    host_name: String,
    torrent_title: String,
    #[serde(default)]
    anime_title: Option<String>,
    magnet_or_url: String,
    info_hash: String,
    file_id: usize,
    file_name: String,
    position_sec: f64,
    duration_sec: f64,
    is_playing: bool,
    playback_rate: f64,
    #[serde(default)]
    subtitle_track: Option<String>,
    #[serde(default)]
    subtitle_track_data: Option<Value>,
    #[serde(default)]
    subtitle_offset_ms: i64,
    #[serde(default)]
    secondary_subtitle_track: Option<String>,
    #[serde(default)]
    secondary_subtitle_track_data: Option<Value>,
    #[serde(default)]
    secondary_subtitle_offset_ms: i64,
    latest_event_id: u64,
    participant_count: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SyncRoomRequest {
    client_id: String,
    #[serde(default)]
    display_name: String,
    position_sec: f64,
    #[serde(default)]
    duration_sec: f64,
    is_playing: bool,
    #[serde(default = "default_rate")]
    playback_rate: f64,
    #[serde(default)]
    last_event_id: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct RoomParticipantInfo {
    client_id: String,
    display_name: String,
    position_sec: f64,
    is_playing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PausedPeerInfo {
    client_id: String,
    display_name: String,
    paused_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SharedMinedCard {
    word: String,
    #[serde(default)]
    reading: Option<String>,
    #[serde(default)]
    definition: Option<String>,
    sentence: String,
    #[serde(default)]
    sentence_translation: Option<String>,
    #[serde(default)]
    word_audio_filename: Option<String>,
    #[serde(default)]
    word_audio_base64: Option<String>,
    #[serde(default)]
    audio_filename: Option<String>,
    #[serde(default)]
    audio_base64: Option<String>,
    #[serde(default)]
    screenshot_filename: Option<String>,
    #[serde(default)]
    screenshot_base64: Option<String>,
    #[serde(default)]
    screenshot_format: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    speaker: Option<String>,
    #[serde(default)]
    anime_title: String,
    #[serde(default)]
    torrent_title: String,
    #[serde(default)]
    info_hash: String,
    #[serde(default)]
    file_id: usize,
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    episode_number: Option<u32>,
    #[serde(default)]
    timestamp_ms: u64,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    extra_fields: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ShareMinedWordRequest {
    client_id: String,
    #[serde(default)]
    miner_name: String,
    card: SharedMinedCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SharedMinedWordEvent {
    event_id: u64,
    miner_client_id: String,
    miner_name: String,
    card: SharedMinedCard,
    created_ms: u64,
}

#[derive(Debug, Clone)]
struct StoredMinedEvent {
    event: SharedMinedWordEvent,
    bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SyncRoomResponse {
    room_id: String,
    participant_count: usize,
    leader_position_sec: f64,
    leader_is_playing: bool,
    lag_sec: f64,
    recommended_playback_rate: Option<f64>,
    peers_paused_over_20s: Vec<PausedPeerInfo>,
    latest_event_id: u64,
    new_mined_events: Vec<SharedMinedWordEvent>,
    #[serde(default)]
    participants: Vec<RoomParticipantInfo>,
}

#[derive(Debug, Clone)]
struct ParticipantState {
    owner: Uuid,
    client_id: String,
    display_name: String,
    position_sec: f64,
    duration_sec: f64,
    is_playing: bool,
    playback_rate: f64,
    last_seen_ms: u64,
    paused_since_ms: Option<u64>,
    is_catching_up: bool,
}

impl ParticipantState {
    fn estimated_position(&self, now: u64) -> f64 {
        let mut pos = self.position_sec.max(0.0);
        if self.is_playing {
            let elapsed_ms = now.saturating_sub(self.last_seen_ms).min(5_000);
            pos += (elapsed_ms as f64 / 1000.0) * self.playback_rate.clamp(0.5, 4.0);
        }
        if self.duration_sec > 0.0 {
            pos.min(self.duration_sec)
        } else {
            pos
        }
    }
}

#[derive(Debug, Clone)]
struct RoomState {
    room_id: String,
    host_client_id: String,
    host_name: String,
    torrent_title: String,
    anime_title: Option<String>,
    cover_url: Option<String>,
    magnet_or_url: String,
    info_hash: String,
    file_id: usize,
    file_name: String,
    subtitle_track: Option<String>,
    subtitle_track_data: Option<Value>,
    subtitle_offset_ms: i64,
    secondary_subtitle_track: Option<String>,
    secondary_subtitle_track_data: Option<Value>,
    secondary_subtitle_offset_ms: i64,
    pin_code: Option<String>,
    participants: HashMap<String, ParticipantState>,
    mined_events: Vec<StoredMinedEvent>,
    next_event_id: u64,
    updated_ms: u64,
}

impl RoomState {
    fn replace_expired_host(&mut self) {
        if !self.participants.contains_key(&self.host_client_id)
            && let Some(next_host) = self.participants.values().min_by_key(|p| &p.client_id)
        {
            self.host_client_id.clone_from(&next_host.client_id);
            self.host_name.clone_from(&next_host.display_name);
        }
    }

    fn require_participant(&self, client_id: &str, owner: Uuid) -> Result<()> {
        let participant = self
            .participants
            .get(client_id)
            .ok_or_else(Error::missing)?;
        if participant.owner != owner {
            return Err(Error::forbidden(
                "This participant belongs to another account",
            ));
        }
        Ok(())
    }

    fn leader_state(&self, now: u64) -> (f64, bool, f64) {
        let playing_leader = self
            .participants
            .values()
            .filter(|p| p.is_playing)
            .max_by(|a, b| {
                a.estimated_position(now)
                    .total_cmp(&b.estimated_position(now))
            });
        if let Some(p) = playing_leader {
            return (p.estimated_position(now), true, p.playback_rate);
        }
        let any_leader = self.participants.values().max_by(|a, b| {
            a.estimated_position(now)
                .total_cmp(&b.estimated_position(now))
        });
        match any_leader {
            Some(p) => (p.estimated_position(now), p.is_playing, p.playback_rate),
            None => (0.0, false, 1.0),
        }
    }

    fn summary(&self, now: u64) -> RoomSummary {
        let (position_sec, is_playing, _) = self.leader_state(now);
        let duration_sec = self
            .participants
            .values()
            .map(|p| p.duration_sec)
            .fold(0.0_f64, f64::max);
        RoomSummary {
            room_id: self.room_id.clone(),
            host_client_id: self.host_client_id.clone(),
            host_name: self.host_name.clone(),
            torrent_title: self.torrent_title.clone(),
            anime_title: self.anime_title.clone(),
            cover_url: self.cover_url.clone(),
            info_hash: self.info_hash.clone(),
            file_id: self.file_id,
            file_name: self.file_name.clone(),
            position_sec,
            duration_sec,
            is_playing,
            has_pin: self.pin_code.is_some(),
            participant_count: self.participants.len(),
            updated_ms: self.updated_ms,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct RoomRegistry {
    rooms: HashMap<String, RoomState>,
}

impl RoomRegistry {
    pub(super) fn prune(&mut self, now: u64) {
        for room in self.rooms.values_mut() {
            room.participants
                .retain(|_, p| now.saturating_sub(p.last_seen_ms) <= PARTICIPANT_STALE_MS);
            room.replace_expired_host();
        }
        self.rooms.retain(|_, r| {
            !r.participants.is_empty() && now.saturating_sub(r.updated_ms) <= ROOM_STALE_MS
        });
    }

    fn list_rooms(&mut self, now: u64) -> Vec<RoomSummary> {
        self.prune(now);
        let mut out: Vec<_> = self.rooms.values().map(|r| r.summary(now)).collect();
        out.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
        out
    }

    fn create_or_update_room(
        &mut self,
        req: CreateRoomRequest,
        owner: Uuid,
        now: u64,
    ) -> Result<CreateRoomResponse> {
        self.prune(now);
        let host_name = if req.host_name.trim().is_empty() {
            "Host".to_string()
        } else {
            req.host_name.trim().to_string()
        };

        let existing_id = req
            .room_id
            .clone()
            .filter(|id| self.rooms.contains_key(id))
            .or_else(|| {
                self.rooms
                    .values()
                    .find(|r| {
                        r.host_client_id == req.host_client_id
                            && r.participants[&r.host_client_id].owner == owner
                    })
                    .map(|r| r.room_id.clone())
            });

        if existing_id.is_none() && self.rooms.len() >= MAX_ROOMS {
            return Err(Error::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "The room limit has been reached",
            ));
        }

        let room_id = existing_id.unwrap_or_else(|| {
            let mut id = format!("wt-{}", generate_pin_code().to_ascii_lowercase());
            while self.rooms.contains_key(&id) {
                id = format!("wt-{}", generate_pin_code().to_ascii_lowercase());
            }
            id
        });

        let room = if let Some(existing) = self.rooms.get_mut(&room_id) {
            existing.require_participant(&existing.host_client_id, owner)?;
            if req.host_client_id != existing.host_client_id {
                return Err(Error::forbidden(
                    "Only the host participant can update the room",
                ));
            }
            existing.host_name = host_name.clone();
            existing.torrent_title = req.torrent_title;
            existing.anime_title = req.anime_title;
            existing.cover_url = req.cover_url;
            existing.magnet_or_url = req.magnet_or_url;
            existing.info_hash = req.info_hash;
            existing.file_id = req.file_id;
            existing.file_name = req.file_name;
            existing.subtitle_track = req.subtitle_track;
            existing.subtitle_track_data = req.subtitle_track_data;
            existing.subtitle_offset_ms = req.subtitle_offset_ms;
            existing.secondary_subtitle_track = req.secondary_subtitle_track;
            existing.secondary_subtitle_track_data = req.secondary_subtitle_track_data;
            existing.secondary_subtitle_offset_ms = req.secondary_subtitle_offset_ms;
            existing.updated_ms = now;

            if req.use_pin {
                if req.regenerate_pin || existing.pin_code.is_none() {
                    existing.pin_code = Some(generate_pin_code());
                }
            } else {
                existing.pin_code = None;
            }

            existing.participants.insert(
                req.host_client_id.clone(),
                ParticipantState {
                    owner,
                    client_id: req.host_client_id,
                    display_name: host_name,
                    position_sec: req.position_sec,
                    duration_sec: req.duration_sec,
                    is_playing: req.is_playing,
                    playback_rate: req.playback_rate,
                    last_seen_ms: now,
                    paused_since_ms: if req.is_playing { None } else { Some(now) },
                    is_catching_up: req.playback_rate > 1.03,
                },
            );
            existing
        } else {
            let pin_code = if req.use_pin {
                Some(generate_pin_code())
            } else {
                None
            };
            let mut participants = HashMap::new();
            participants.insert(
                req.host_client_id.clone(),
                ParticipantState {
                    owner,
                    client_id: req.host_client_id.clone(),
                    display_name: host_name.clone(),
                    position_sec: req.position_sec,
                    duration_sec: req.duration_sec,
                    is_playing: req.is_playing,
                    playback_rate: req.playback_rate,
                    last_seen_ms: now,
                    paused_since_ms: if req.is_playing { None } else { Some(now) },
                    is_catching_up: req.playback_rate > 1.03,
                },
            );
            let state = RoomState {
                room_id: room_id.clone(),
                host_client_id: req.host_client_id,
                host_name,
                torrent_title: req.torrent_title,
                anime_title: req.anime_title,
                cover_url: req.cover_url,
                magnet_or_url: req.magnet_or_url,
                info_hash: req.info_hash,
                file_id: req.file_id,
                file_name: req.file_name,
                subtitle_track: req.subtitle_track,
                subtitle_track_data: req.subtitle_track_data,
                subtitle_offset_ms: req.subtitle_offset_ms,
                secondary_subtitle_track: req.secondary_subtitle_track,
                secondary_subtitle_track_data: req.secondary_subtitle_track_data,
                secondary_subtitle_offset_ms: req.secondary_subtitle_offset_ms,
                pin_code,
                participants,
                mined_events: Vec::new(),
                next_event_id: 1,
                updated_ms: now,
            };
            self.rooms.entry(room_id.clone()).or_insert(state)
        };

        Ok(CreateRoomResponse {
            room_id,
            has_pin: room.pin_code.is_some(),
            pin_code: room.pin_code.clone(),
            room: room.summary(now),
        })
    }

    fn join_room(
        &mut self,
        room_id: &str,
        req: JoinRoomRequest,
        owner: Uuid,
        now: u64,
    ) -> Result<JoinRoomResponse> {
        self.prune(now);
        let Some(room) = self.rooms.get_mut(room_id) else {
            return Err(Error::missing());
        };

        if req.client_id.trim().is_empty() {
            return Err(Error::bad("client_id is required"));
        }
        match room.participants.get(&req.client_id) {
            Some(participant) if participant.owner != owner => {
                return Err(Error::conflict(
                    "This client ID is already in use in this room",
                ));
            }
            None if room.participants.len() >= MAX_PARTICIPANTS_PER_ROOM => {
                return Err(Error::conflict("This room is full"));
            }
            _ => {}
        }

        if let Some(expected_pin) = &room.pin_code {
            let provided = req.pin_code.as_deref().unwrap_or("").trim();
            if provided.len() != 6 || !provided.eq_ignore_ascii_case(expected_pin) {
                return Err(Error::forbidden("Invalid 6-character PIN code."));
            }
        }

        let (leader_pos, leader_playing, leader_rate) = room.leader_state(now);
        let duration_sec = room
            .participants
            .values()
            .map(|p| p.duration_sec)
            .fold(0.0_f64, f64::max);

        let display_name = if req.display_name.trim().is_empty() {
            "Learner".to_string()
        } else {
            req.display_name.trim().to_string()
        };

        room.participants.insert(
            req.client_id.clone(),
            ParticipantState {
                owner,
                client_id: req.client_id,
                display_name,
                position_sec: leader_pos,
                duration_sec,
                is_playing: leader_playing,
                playback_rate: leader_rate,
                last_seen_ms: now,
                paused_since_ms: if leader_playing { None } else { Some(now) },
                is_catching_up: false,
            },
        );
        room.updated_ms = now;

        Ok(JoinRoomResponse {
            room_id: room.room_id.clone(),
            host_name: room.host_name.clone(),
            torrent_title: room.torrent_title.clone(),
            anime_title: room.anime_title.clone(),
            magnet_or_url: room.magnet_or_url.clone(),
            info_hash: room.info_hash.clone(),
            file_id: room.file_id,
            file_name: room.file_name.clone(),
            position_sec: leader_pos,
            duration_sec,
            is_playing: leader_playing,
            playback_rate: leader_rate,
            subtitle_track: room.subtitle_track.clone(),
            subtitle_track_data: room.subtitle_track_data.clone(),
            subtitle_offset_ms: room.subtitle_offset_ms,
            secondary_subtitle_track: room.secondary_subtitle_track.clone(),
            secondary_subtitle_track_data: room.secondary_subtitle_track_data.clone(),
            secondary_subtitle_offset_ms: room.secondary_subtitle_offset_ms,
            latest_event_id: room.next_event_id.saturating_sub(1),
            participant_count: room.participants.len(),
        })
    }

    fn sync_room(
        &mut self,
        room_id: &str,
        req: SyncRoomRequest,
        owner: Uuid,
        now: u64,
    ) -> Result<SyncRoomResponse> {
        self.prune(now);
        let Some(room) = self.rooms.get_mut(room_id) else {
            return Err(Error::missing());
        };

        room.require_participant(&req.client_id, owner)?;

        let display_name = if req.display_name.trim().is_empty() {
            "Learner".to_string()
        } else {
            req.display_name.trim().to_string()
        };

        let prev_paused_since = room
            .participants
            .get(&req.client_id)
            .and_then(|p| p.paused_since_ms);
        let was_catching_up = room
            .participants
            .get(&req.client_id)
            .is_some_and(|p| p.is_catching_up);

        let paused_since_ms = if req.is_playing {
            None
        } else {
            Some(prev_paused_since.unwrap_or(now))
        };

        let client_id_key = req.client_id.clone();
        room.participants.insert(
            client_id_key.clone(),
            ParticipantState {
                owner,
                client_id: req.client_id.clone(),
                display_name,
                position_sec: req.position_sec.max(0.0),
                duration_sec: req.duration_sec.max(0.0),
                is_playing: req.is_playing,
                playback_rate: req.playback_rate,
                last_seen_ms: now,
                paused_since_ms,
                is_catching_up: was_catching_up,
            },
        );
        room.updated_ms = now;

        let (leader_position_sec, leader_is_playing, _) = room.leader_state(now);
        let lag_sec = (leader_position_sec - req.position_sec).max(0.0);

        let recommended_playback_rate = if req.is_playing && room.participants.len() > 1 {
            compute_catchup_rate_hysteresis(lag_sec, was_catching_up)
        } else {
            None
        };
        if let Some(p) = room.participants.get_mut(&client_id_key) {
            p.is_catching_up = recommended_playback_rate.is_some();
        }

        let peers_paused_over_20s: Vec<PausedPeerInfo> = room
            .participants
            .values()
            .filter(|p| p.client_id != req.client_id && !p.is_playing)
            .filter_map(|p| {
                let paused_ms = p.paused_since_ms.map(|t| now.saturating_sub(t))?;
                (paused_ms > PAUSE_ALERT_MS).then(|| PausedPeerInfo {
                    client_id: p.client_id.clone(),
                    display_name: p.display_name.clone(),
                    paused_seconds: paused_ms / 1000,
                })
            })
            .collect();

        let latest_event_id = room.next_event_id.saturating_sub(1);
        let new_mined_events = room
            .mined_events
            .iter()
            .map(|stored| &stored.event)
            .filter(|ev| ev.event_id > req.last_event_id && ev.miner_client_id != req.client_id)
            .cloned()
            .collect();

        let mut participants: Vec<RoomParticipantInfo> = room
            .participants
            .values()
            .map(|p| RoomParticipantInfo {
                client_id: p.client_id.clone(),
                display_name: p.display_name.clone(),
                position_sec: p.estimated_position(now),
                is_playing: p.is_playing,
            })
            .collect();
        participants.sort_by(|a, b| {
            a.display_name
                .cmp(&b.display_name)
                .then_with(|| a.client_id.cmp(&b.client_id))
        });

        Ok(SyncRoomResponse {
            room_id: room.room_id.clone(),
            participant_count: room.participants.len(),
            leader_position_sec,
            leader_is_playing,
            lag_sec,
            recommended_playback_rate,
            peers_paused_over_20s,
            latest_event_id,
            new_mined_events,
            participants,
        })
    }

    fn push_mined_event(
        &mut self,
        room_id: &str,
        req: ShareMinedWordRequest,
        bytes: usize,
        owner: Uuid,
        now: u64,
    ) -> Result<SharedMinedWordEvent> {
        self.prune(now);
        let Some(room) = self.rooms.get_mut(room_id) else {
            return Err(Error::missing());
        };

        room.require_participant(&req.client_id, owner)?;

        let miner_name = if req.miner_name.trim().is_empty() {
            room.participants
                .get(&req.client_id)
                .map(|p| p.display_name.clone())
                .unwrap_or_else(|| "Partner".to_string())
        } else {
            req.miner_name.trim().to_string()
        };

        let is_pos_beacon = req.card.word == "__wt_pos__";
        if is_pos_beacon {
            let cid = &req.client_id;
            room.mined_events.retain(|stored| {
                !(stored.event.miner_client_id == *cid && stored.event.card.word == "__wt_pos__")
            });
        }

        let event_id = room.next_event_id;
        room.next_event_id += 1;
        let event = SharedMinedWordEvent {
            event_id,
            miner_client_id: req.client_id,
            miner_name,
            card: req.card,
            created_ms: now,
        };
        room.mined_events.push(StoredMinedEvent {
            event: event.clone(),
            bytes,
        });
        let mut retained_bytes = 0;
        let retained = room
            .mined_events
            .iter()
            .rev()
            .take(MAX_MINED_EVENTS_PER_ROOM)
            .take_while(|stored| {
                retained_bytes += stored.bytes;
                retained_bytes <= MAX_MINED_BYTES_PER_ROOM
            })
            .count();
        let excess = room.mined_events.len() - retained;
        room.mined_events.drain(..excess);
        room.updated_ms = now;
        Ok(event)
    }

    fn leave_room(
        &mut self,
        room_id: &str,
        client_id: Option<&str>,
        owner: Uuid,
        now: u64,
    ) -> Result<()> {
        self.prune(now);
        let Some(room) = self.rooms.get_mut(room_id) else {
            return Ok(());
        };
        let participant = client_id.unwrap_or(&room.host_client_id);
        room.require_participant(participant, owner)?;
        if let Some(client_id) = client_id {
            room.participants.remove(client_id);
            room.replace_expired_host();
            if !room.participants.is_empty() {
                return Ok(());
            }
        }
        self.rooms.remove(room_id);
        Ok(())
    }
}

fn compute_catchup_rate_hysteresis(lag_sec: f64, was_catching_up: bool) -> Option<f64> {
    if was_catching_up {
        if lag_sec <= 0.20 {
            return None;
        }
        let ramp = ((lag_sec - 0.20) / 3.0).clamp(0.0, 1.0);
        let rate = 1.10 + ramp * (1.50 - 1.10);
        Some((rate * 20.0).round() / 20.0)
    } else if lag_sec >= 0.75 {
        let ramp = ((lag_sec - 0.75) / 3.0).clamp(0.0, 1.0);
        let rate = 1.12 + ramp * (1.50 - 1.12);
        Some((rate * 20.0).round() / 20.0)
    } else {
        None
    }
}

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/health", get(health))
        .route("/rooms", get(list_rooms).post(create_room))
        .route("/rooms/{room_id}/join", post(join_room))
        .route("/rooms/{room_id}/sync", post(sync_room))
        .route(
            "/rooms/{room_id}/mined",
            post(share_mined).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
        )
        .route("/rooms/{room_id}", delete(leave_room))
}

async fn health(State(app): State<App>) -> Json<HealthResponse> {
    Json(HealthResponse {
        ok: true,
        service: "shinchoku".into(),
        active_rooms: app
            .watch_together
            .rooms
            .lock()
            .unwrap()
            .list_rooms(now_ms())
            .len(),
    })
}

async fn list_rooms(State(app): State<App>) -> Json<Vec<RoomSummary>> {
    Json(
        app.watch_together
            .rooms
            .lock()
            .unwrap()
            .list_rooms(now_ms()),
    )
}

async fn create_room(
    State(app): State<App>,
    Extension(owner): Extension<Uuid>,
    Json(req): Json<CreateRoomRequest>,
) -> Result<Json<CreateRoomResponse>> {
    if req.host_client_id.trim().is_empty() || req.torrent_title.trim().is_empty() {
        return Err(Error::bad("host_client_id and torrent_title are required"));
    }
    app.watch_together
        .rooms
        .lock()
        .unwrap()
        .create_or_update_room(req, owner, now_ms())
        .map(Json)
}

async fn join_room(
    State(app): State<App>,
    Extension(owner): Extension<Uuid>,
    Path(room_id): Path<String>,
    Json(req): Json<JoinRoomRequest>,
) -> Result<Json<JoinRoomResponse>> {
    app.watch_together
        .rooms
        .lock()
        .unwrap()
        .join_room(&room_id, req, owner, now_ms())
        .map(Json)
}

async fn sync_room(
    State(app): State<App>,
    Extension(owner): Extension<Uuid>,
    Path(room_id): Path<String>,
    Json(req): Json<SyncRoomRequest>,
) -> Result<Json<SyncRoomResponse>> {
    app.watch_together
        .rooms
        .lock()
        .unwrap()
        .sync_room(&room_id, req, owner, now_ms())
        .map(Json)
}

async fn share_mined(
    State(app): State<App>,
    Extension(owner): Extension<Uuid>,
    Path(room_id): Path<String>,
    Json(req): Json<ShareMinedWordRequest>,
) -> Result<Json<SharedMinedWordEvent>> {
    let bytes = serde_json::to_vec(&req).map_err(Error::internal)?.len();
    if bytes > MAX_MINED_BYTES_PER_ROOM {
        return Err(Error::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The mined card is too large",
        ));
    }
    app.watch_together
        .rooms
        .lock()
        .unwrap()
        .push_mined_event(&room_id, req, bytes, owner, now_ms())
        .map(Json)
}

#[derive(Deserialize)]
struct LeaveQuery {
    client_id: Option<String>,
}

async fn leave_room(
    State(app): State<App>,
    Extension(owner): Extension<Uuid>,
    Path(room_id): Path<String>,
    Query(query): Query<LeaveQuery>,
) -> Result<StatusCode> {
    app.watch_together.rooms.lock().unwrap().leave_room(
        &room_id,
        query.client_id.as_deref(),
        owner,
        now_ms(),
    )?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn create_request(client_id: String) -> CreateRoomRequest {
        serde_json::from_value(json!({
            "host_client_id": client_id,
            "torrent_title": "Episode",
            "magnet_or_url": "magnet:example",
            "info_hash": "example",
            "file_id": 0,
            "file_name": "episode.mkv"
        }))
        .unwrap()
    }

    #[test]
    fn limits_new_rooms_and_participants_without_blocking_updates() {
        let mut registry = RoomRegistry::default();
        let host = Uuid::from_u128(1);
        let guest = Uuid::from_u128(2);
        for id in 0..64 {
            registry
                .create_or_update_room(create_request(format!("host-{id}")), host, 0)
                .unwrap();
        }
        let error = registry
            .create_or_update_room(create_request("extra".into()), host, 0)
            .unwrap_err();
        assert_eq!(error.status, StatusCode::SERVICE_UNAVAILABLE);
        let room_id = registry
            .create_or_update_room(create_request("host-0".into()), host, 0)
            .unwrap()
            .room_id;
        assert_eq!(registry.rooms.len(), 64);

        let join = |registry: &mut RoomRegistry, id: usize| {
            registry.join_room(
                &room_id,
                JoinRoomRequest {
                    client_id: format!("guest-{id}"),
                    display_name: String::new(),
                    pin_code: None,
                },
                guest,
                0,
            )
        };
        for id in 0..63 {
            join(&mut registry, id).unwrap();
        }
        assert_eq!(join(&mut registry, 0).unwrap().participant_count, 64);
        assert_eq!(
            join(&mut registry, 63).unwrap_err().status,
            StatusCode::CONFLICT
        );
    }

    #[test]
    fn mined_history_evicts_the_oldest_payloads_over_128_mib() {
        let mut registry = RoomRegistry::default();
        let host = Uuid::from_u128(1);
        let room_id = registry
            .create_or_update_room(create_request("host".into()), host, 0)
            .unwrap()
            .room_id;
        let request: ShareMinedWordRequest = serde_json::from_value(json!({
            "client_id": "host",
            "card": { "word": "example", "sentence": "An example." }
        }))
        .unwrap();

        for _ in 0..5 {
            registry
                .push_mined_event(&room_id, request.clone(), 32 * 1024 * 1024, host, 0)
                .unwrap();
        }
        let retained = &registry.rooms[&room_id].mined_events;
        assert_eq!(retained.len(), 4);
        assert_eq!(retained[0].event.event_id, 2);
        assert_eq!(retained[3].event.event_id, 5);
    }
}
