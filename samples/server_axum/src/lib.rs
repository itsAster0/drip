use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use drip_embed::{CallError, CallLimits, Runtime, Value};
use std::sync::Arc;

/// Per-request limits for the CSV parser route.
const PARSE_LIMITS: CallLimits = CallLimits {
    steps: 2_000_000,
    memory: 4 << 20,
    depth: 128,
    copies: 2_000_000,
};

/// Builds the axum router backed by a shared Drip [`Runtime`].
pub fn app(runtime: Arc<Runtime>) -> Router {
    Router::new()
        .route("/parse", post(parse_csv))
        .with_state(runtime)
}

async fn parse_csv(State(runtime): State<Arc<Runtime>>, body: String) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        runtime.call_with("ledger.parse_csv", &[Value::from(body)], PARSE_LIMITS)
    })
    .await;

    match result {
        Ok(Ok(value)) => json_response(StatusCode::OK, value.to_json()),
        Ok(Err(CallError::Failed(err))) => {
            json_error(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string())
        }
        Ok(Err(CallError::Busy)) => json_error(StatusCode::SERVICE_UNAVAILABLE, "server busy"),
        Ok(Err(
            err @ (CallError::StepLimit(_) | CallError::MemoryLimit(_) | CallError::DepthLimit(_)),
        )) => json_error(StatusCode::UNPROCESSABLE_ENTITY, &err.to_string()),
        Ok(Err(err)) => json_error(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
        Err(_) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "worker task failed"),
    }
}

fn json_response(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

fn json_error(status: StatusCode, message: &str) -> Response {
    let body = Value::record([("error", Value::from(message))]).to_json();
    json_response(status, body)
}
