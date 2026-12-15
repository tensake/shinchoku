use std::{
    io::{self, BufWriter, Write},
    sync::Arc,
};

use axum::{
    body::{Body, Bytes},
    extract::Request,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{Stream, StreamExt};
use tempfile::{NamedTempFile, TempPath};
use tokio_util::io::ReaderStream;

use super::{
    MAX_MINED_BYTES_PER_ROOM, ShareMinedWordRequest, SharedMinedWordEvent, SyncRoomResponse,
};
use crate::error::{Error, Result};

const UPLOAD_LIMIT: usize = 32 * 1024 * 1024;
const INLINE_LIMIT: usize = 16 * 1024;

// Keep frequent, small position beacons in memory. Media lives only as long
// as the history entry or a response currently sending it to a participant.
#[derive(Debug)]
pub(super) enum CardBody {
    Inline(Bytes),
    File(TempPath),
}

pub(super) struct Prepared {
    pub client_id: String,
    pub miner_name: String,
    pub card: CardBody,
    pub is_pos_beacon: bool,
    pub bytes: usize,
}

// Count the same normalized request bytes as the retention policy without
// allocating another copy of the encoded media.
struct Size(usize);

impl Write for Size {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) async fn prepare(req: Request) -> Result<Prepared> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<mime::Mime>().ok());
    if !content_type.is_some_and(|m| {
        m.type_() == mime::APPLICATION
            && (m.subtype() == mime::JSON || m.suffix() == Some(mime::JSON))
    }) {
        return Err(Error::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Expected JSON",
        ));
    }

    // Collect directly into a single buffer, including for chunked uploads.
    // The usual Json extractor coalesces the chunks, then copies media again.
    let length = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .unwrap_or(0);
    let too_large = || Error::new(StatusCode::PAYLOAD_TOO_LARGE, "The mined card is too large");
    if length > UPLOAD_LIMIT {
        return Err(too_large());
    }
    let mut bytes = Vec::with_capacity(length);
    let mut stream = req.into_body().into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Error::bad("Invalid request body"))?;
        if chunk.len() > UPLOAD_LIMIT - bytes.len() {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    tokio::task::spawn_blocking(move || encode(&bytes))
        .await
        .map_err(Error::internal)?
}

pub(super) fn encode(bytes: &[u8]) -> Result<Prepared> {
    let req: ShareMinedWordRequest<'_> = serde_json::from_slice(bytes).map_err(|err| {
        if err.is_data() {
            Error::new(StatusCode::UNPROCESSABLE_ENTITY, err.to_string())
        } else {
            Error::bad(err.to_string())
        }
    })?;
    let mut size = Size(0);
    serde_json::to_writer(&mut size, &req).map_err(Error::internal)?;
    if size.0 > MAX_MINED_BYTES_PER_ROOM {
        return Err(Error::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The mined card is too large",
        ));
    }
    let is_pos_beacon = req.card.word == "__wt_pos__";
    let card = if size.0 <= INLINE_LIMIT {
        CardBody::Inline(
            serde_json::to_vec(&req.card)
                .map_err(Error::internal)?
                .into(),
        )
    } else {
        let mut file = NamedTempFile::new().map_err(Error::internal)?;
        {
            let mut out = BufWriter::new(&mut file);
            serde_json::to_writer(&mut out, &req.card).map_err(Error::internal)?;
            out.flush().map_err(Error::internal)?;
        }
        CardBody::File(file.into_temp_path())
    };
    Ok(Prepared {
        client_id: req.client_id,
        miner_name: req.miner_name,
        card,
        is_pos_beacon,
        bytes: size.0,
    })
}

// The two envelopes are structs; append the streamed field after their
// ordinary serde-encoded fields. Only fixed delimiters are added by hand.
fn prefix(value: &impl serde::Serialize, field: &[u8]) -> serde_json::Result<Bytes> {
    let mut json = serde_json::to_vec(value)?;
    assert_eq!(json.pop(), Some(b'}'));
    json.extend_from_slice(field);
    Ok(json.into())
}

pub(super) fn sync_response(sync: SyncRoomResponse) -> Result<Response> {
    let start = prefix(&sync, br#","new_mined_events":["#).map_err(Error::internal)?;
    Ok(response(Some(start), sync.new_mined_events))
}

pub(super) fn event_response(event: Arc<SharedMinedWordEvent>) -> Response {
    response(None, vec![event])
}

fn response(start: Option<Bytes>, events: Vec<Arc<SharedMinedWordEvent>>) -> Response {
    (
        [(header::CONTENT_TYPE, "application/json")],
        Body::from_stream(stream(start, events)),
    )
        .into_response()
}

fn stream(
    start: Option<Bytes>,
    events: Vec<Arc<SharedMinedWordEvent>>,
) -> impl Stream<Item = io::Result<Bytes>> {
    async_stream::try_stream! {
        let array = start.is_some();
        if let Some(start) = start {
            yield start;
        }
        for (index, event) in events.into_iter().enumerate() {
            if index != 0 {
                yield Bytes::from_static(b",");
            }
            yield prefix(event.as_ref(), br#","card":"#)?;
            match &event.card {
                CardBody::Inline(bytes) => yield bytes.clone(),
                CardBody::File(path) => {
                    let file = tokio::fs::File::open(path).await?;
                    let mut chunks = ReaderStream::with_capacity(file, 64 * 1024);
                    while let Some(chunk) = chunks.next().await {
                        yield chunk?;
                    }
                }
            }
            yield Bytes::from_static(b"}");
        }
        if array {
            yield Bytes::from_static(b"]}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn chunked_upload_cannot_bypass_media_limit() {
        let chunk = Bytes::from(vec![b'a'; 1024 * 1024]);
        let chunks =
            futures_util::stream::iter((0..33).map(move |_| Ok::<_, io::Error>(chunk.clone())));
        let req = Request::post("/")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from_stream(chunks))
            .unwrap();
        assert!(matches!(
            prepare(req).await,
            Err(err) if err.status == StatusCode::PAYLOAD_TOO_LARGE
        ));
    }
}
