use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::app::AppState;
use crate::assistant::{Input, Recognition, VoiceReply, VoiceSettings};
use crate::auth::{Admin, AuthUser, Lang};
use crate::error::{ApiError, ApiResult};

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(voice_status))
        .routes(routes!(voice_settings, save_voice_settings))
        .routes(routes!(transcribe))
        .routes(routes!(utterance))
        .routes(routes!(confirm_voice, cancel_voice))
}

#[derive(Serialize, ToSchema)]
struct VoiceStatus {
    online: bool,
}

#[utoipa::path(get, path = "/assistant/status", tag = "assistant", responses((status = 200, body = VoiceStatus)))]
async fn voice_status(_: AuthUser, State(state): State<AppState>) -> Json<VoiceStatus> {
    Json(VoiceStatus {
        online: state.assistant.online().await,
    })
}

#[utoipa::path(get, path = "/assistant/settings", tag = "assistant", responses((status = 200, body = VoiceSettings), (status = 403)))]
async fn voice_settings(_: Admin, State(state): State<AppState>) -> Json<VoiceSettings> {
    Json(state.assistant.settings().await)
}

#[utoipa::path(put, path = "/assistant/settings", tag = "assistant", request_body = Recognition,
    responses((status = 204), (status = 400), (status = 403)))]
async fn save_voice_settings(
    _: Admin,
    State(state): State<AppState>,
    Json(body): Json<Recognition>,
) -> ApiResult<StatusCode> {
    state.assistant.save(&state.pool, body).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct TypedCommand {
    text: String,
}

#[derive(Serialize, ToSchema)]
struct Transcription {
    language: Lang,
    text: String,
}

#[utoipa::path(post, path = "/assistant/transcribe", tag = "assistant",
    request_body(content = Vec<u8>, content_type = "audio/wav"),
    responses((status = 200, body = Transcription), (status = 400), (status = 401), (status = 403), (status = 429), (status = 503)))]
async fn transcribe(
    Admin(user): Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Transcription>> {
    let (language, text) = state.assistant.test_speech(&user, recording(&headers, body)?).await?;
    Ok(Json(Transcription { language, text }))
}

fn content_type(headers: &HeaderMap) -> Option<&str> {
    headers.get(CONTENT_TYPE)?.to_str().ok()?.split(';').next()
}

fn recording(headers: &HeaderMap, body: Bytes) -> ApiResult<Bytes> {
    if content_type(headers) != Some("audio/wav") || !valid_wav(&body) {
        return Err(ApiError::BadRequest("expected a 16 kHz mono PCM WAV recording".into()));
    }
    Ok(body)
}

#[utoipa::path(post, path = "/assistant/utterances", tag = "assistant",
    request_body(content((TypedCommand = "application/json"), (Vec<u8> = "audio/wav"))),
    responses((status = 200, body = VoiceReply), (status = 400), (status = 403), (status = 429), (status = 503)))]
async fn utterance(
    user: AuthUser,
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<VoiceReply>> {
    let input = if content_type(&headers) == Some("application/json") {
        let command: TypedCommand =
            serde_json::from_slice(&body).map_err(|_| ApiError::BadRequest("invalid command".into()))?;
        if command.text.trim().is_empty() || command.text.len() > 1024 {
            return Err(ApiError::BadRequest("expected a command of up to 1024 bytes".into()));
        }
        Input::Text(command.text)
    } else {
        Input::Audio(recording(&headers, body)?)
    };
    state.assistant.run(&state, &user, input).await.map(Json)
}

pub(super) const MAX_WAV_BYTES: usize = 44 + 320_000;

fn valid_wav(body: &[u8]) -> bool {
    let Some((header, samples)) = body.split_at_checked(44) else {
        return false;
    };
    body.len() <= MAX_WAV_BYTES
        && !samples.is_empty()
        && samples.len().is_multiple_of(2)
        && &header[..4] == b"RIFF"
        && header[4..8] == ((body.len() - 8) as u32).to_le_bytes()
        && &header[8..16] == b"WAVEfmt "
        && header[16..20] == 16_u32.to_le_bytes()
        && header[20..22] == 1_u16.to_le_bytes()
        && header[22..24] == 1_u16.to_le_bytes()
        && header[24..28] == 16_000_u32.to_le_bytes()
        && header[28..32] == 32_000_u32.to_le_bytes()
        && header[32..34] == 2_u16.to_le_bytes()
        && header[34..36] == 16_u16.to_le_bytes()
        && &header[36..40] == b"data"
        && header[40..44] == (samples.len() as u32).to_le_bytes()
}

#[utoipa::path(post, path = "/assistant/confirmations/{id}", tag = "assistant",
    responses((status = 200, body = VoiceReply), (status = 404), (status = 429)))]
async fn confirm_voice(
    user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<VoiceReply>> {
    state.assistant.confirm(&state, &user, &id).await.map(Json)
}

#[utoipa::path(delete, path = "/assistant/confirmations/{id}", tag = "assistant",
    responses((status = 204), (status = 404)))]
async fn cancel_voice(user: AuthUser, State(state): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    state.assistant.cancel(&user, &id)?;
    Ok(StatusCode::NO_CONTENT)
}
