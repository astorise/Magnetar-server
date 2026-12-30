use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use magnetar_runtime::output_constraints::OutputConstraintError;
use magnetar_runtime::production_model_ingestion::ProductionIngestionError;
use magnetar_runtime::{E2eConformanceError, FirstNativeRuntimeError, InferenceApiError};
use serde::Serialize;

/// OpenAI-compatible JSON error envelope.
#[derive(Debug, Serialize)]
pub struct OpenAiErrorEnvelope {
    pub error: OpenAiErrorBody,
}

#[derive(Debug, Serialize)]
pub struct OpenAiErrorBody {
    pub message: String,
    #[serde(rename = "type")]
    pub error_type: String,
    pub code: String,
}

/// Structured HTTP API error returned by `magnetar-server`.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub error_type: &'static str,
    pub code: String,
    pub message: String,
}

impl ApiError {
    pub fn bad_request(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            error_type: "invalid_request_error",
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            error_type: "authentication_error",
            code: "invalid_api_key".into(),
            message: message.into(),
        }
    }

    pub fn not_found(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            error_type: "not_found_error",
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn conflict(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            error_type: "conflict_error",
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn service_unavailable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            error_type: "server_error",
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn too_many_requests(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            error_type: "rate_limit_error",
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn internal(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            error_type: "server_error",
            code: code.into(),
            message: message.into(),
        }
    }

    /// A request whose output constraint the Runtime cannot compile: an
    /// unsupported grammar feature is `unsupported_output_constraint`, any
    /// other malformed or over-budget grammar is `invalid_output_constraint`.
    /// Both are client errors (400), never an unconstrained fallback.
    pub fn from_constraint_error(error: OutputConstraintError) -> Self {
        let code = match &error {
            OutputConstraintError::Unsupported { .. } => "unsupported_output_constraint",
            _ => "invalid_output_constraint",
        };
        Self::bad_request(code, error.to_string())
    }

    /// A checkpoint the loader refuses: a missing or malformed part.
    pub fn from_ingestion_error(error: ProductionIngestionError) -> Self {
        Self::bad_request("artifact-invalid", error.to_string())
    }

    /// A checkpoint the Runtime cannot build a model from.
    pub fn from_conformance_error(error: E2eConformanceError) -> Self {
        Self::bad_request("artifact-invalid", error.to_string())
    }

    /// An error of a checkpoint's load or generation.
    pub fn from_inference_error(error: InferenceApiError) -> Self {
        let message = error.to_string();
        match error {
            InferenceApiError::ModelResolutionFailed { .. }
            | InferenceApiError::ModelLoadingFailed { .. }
            | InferenceApiError::WeightContentDigestMismatch { .. }
            | InferenceApiError::WeightShapeOrDtypeMismatch { .. } => {
                Self::bad_request("artifact-invalid", message)
            }
            InferenceApiError::TokenizationFailed { .. }
            | InferenceApiError::GenerationRejected { .. }
            | InferenceApiError::StopConditionInvalid { .. }
            | InferenceApiError::Unsupported { .. } => {
                Self::bad_request("generation-rejected", message)
            }
            InferenceApiError::MemoryAdmissionFailed { .. }
            | InferenceApiError::ProviderUnavailable { .. }
            | InferenceApiError::DeviceUnavailable { .. } => {
                Self::service_unavailable("provider-unavailable", message)
            }
            _ => Self::internal("generation-failed", message),
        }
    }

    pub fn from_runtime_error(error: FirstNativeRuntimeError) -> Self {
        let code = error.code().to_string();
        let message = error.reason().to_string();
        match error.code() {
            "model-not-found" => Self::not_found(code, message),
            "artifact-invalid" => Self::bad_request(code, message),
            "trust-rejected" => Self {
                status: StatusCode::FORBIDDEN,
                error_type: "permission_error",
                code,
                message,
            },
            "provider-unavailable" | "component-load-failed" | "plan-unavailable" => {
                Self::service_unavailable(code, message)
            }
            "generation-cancelled" => Self {
                status: StatusCode::REQUEST_TIMEOUT,
                error_type: "cancelled_error",
                code,
                message,
            },
            _ => Self::internal(code, message),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = OpenAiErrorEnvelope {
            error: OpenAiErrorBody {
                message: self.message,
                error_type: self.error_type.to_string(),
                code: self.code,
            },
        };
        (self.status, Json(body)).into_response()
    }
}
