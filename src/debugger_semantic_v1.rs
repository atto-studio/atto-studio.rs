//! Pure client models and bounded parsers for `atto-debugger.rs`'s semantic
//! debug protocol (`atto.debug.semantic.v1`).
//!
//! Atto Studio intentionally does **not** duplicate the debugger engine,
//! authorization guards, or runtime probe mechanics. Instead, this module
//! builds canonical `atto/*` semantic DAP requests and parses bounded,
//! fail-closed responses into view models for:
//! - Memory Inspector (semantic allocations + capability-gated raw memory),
//! - Ownership Graph,
//! - Actor Heap and TenantVM tree views, and
//! - Mutation-rejection explanations.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Maximum serialized semantic protocol response size accepted by the client (2 MiB).
pub const MAX_SEMANTIC_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

/// Maximum length of a tenant, actor, or allocation identifier.
pub const MAX_IDENTIFIER_LEN: usize = 128;

/// Capability advertised by an attached `atto-debugger.rs` backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticCapability {
    /// Inspect semantic allocations by logical allocation ID.
    SemanticInspection,
    /// Query ownership and borrow-chain graphs.
    OwnershipGraph,
    /// Inspect per-actor heap summaries.
    ActorHeapTree,
    /// Inspect TenantVM topology and isolation boundaries.
    TenantVmTopology,
    /// Optional native capability: read physical raw memory bytes.
    PhysicalRawMemoryRead,
    /// Optional native capability: instruction-level stepping.
    InstructionStepping,
}

/// Capability manifest separating universal Core Semantic capabilities from
/// optional native-only capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilityManifest {
    /// Capabilities guaranteed across semantic backends (LLVM, WASM, VM).
    pub core_semantic: Vec<SemanticCapability>,
    /// Optional capabilities available only when the target backend supports them.
    pub optional_native: Vec<SemanticCapability>,
}

impl CapabilityManifest {
    /// Returns `true` if `capability` is advertised in either core or optional tiers.
    #[must_use]
    pub fn supports(&self, capability: SemanticCapability) -> bool {
        self.core_semantic.contains(&capability) || self.optional_native.contains(&capability)
    }

    /// Returns `true` if the backend explicitly advertises [`SemanticCapability::PhysicalRawMemoryRead`].
    #[must_use]
    pub fn supports_physical_raw_memory(&self) -> bool {
        self.supports(SemanticCapability::PhysicalRawMemoryRead)
    }
}

/// Client-side session policy sent with semantic debugger requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPolicy {
    /// Target TenantVM identifier for scoped authorization.
    pub tenant_vm_id: String,
    /// Whether the session is attached in read-only mode (default `true`).
    pub read_only: bool,
}

impl SessionPolicy {
    /// Create a default read-only session policy for `tenant_vm_id`.
    pub fn read_only_for_tenant(
        tenant_vm_id: impl Into<String>,
    ) -> Result<Self, SemanticClientError> {
        let tenant_vm_id = validate_identifier(tenant_vm_id.into())?;
        Ok(Self {
            tenant_vm_id,
            read_only: true,
        })
    }
}

/// Fail-closed error type for the semantic debugger client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticClientError {
    /// Serialized payload exceeded [`MAX_SEMANTIC_PAYLOAD_BYTES`].
    PayloadTooLarge,
    /// Input JSON was malformed or did not match the schema.
    InvalidJson,
    /// Identifier was empty, oversized, or contained disallowed characters.
    InvalidIdentifier,
    /// Server rejected the request due to TenantVM authorization failure.
    PermissionDenied {
        /// Human-readable server reason.
        reason: String,
    },
    /// Server rejected a mutating operation on a read-only debug session.
    ReadOnlySession {
        /// Human-readable server reason.
        reason: String,
    },
    /// Backend does not support the requested optional capability (e.g. raw memory on WASM).
    UnsupportedCapability {
        /// Capability name or server message.
        capability: String,
    },
    /// Any other structured protocol error returned by the debugger backend.
    ProtocolError {
        /// Stable machine error code.
        code: String,
        /// Human-readable error message.
        message: String,
    },
}

impl SemanticClientError {
    /// Stable snake_case error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::PayloadTooLarge => "payload_too_large",
            Self::InvalidJson => "invalid_json",
            Self::InvalidIdentifier => "invalid_identifier",
            Self::PermissionDenied { .. } => "permission_denied",
            Self::ReadOnlySession { .. } => "read_only_session",
            Self::UnsupportedCapability { .. } => "unsupported_capability",
            Self::ProtocolError { .. } => "protocol_error",
        }
    }
}

impl fmt::Display for SemanticClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PayloadTooLarge => f.write_str("semantic debugger payload exceeds size limit"),
            Self::InvalidJson => f.write_str("invalid semantic debugger JSON payload"),
            Self::InvalidIdentifier => f.write_str("invalid semantic debugger identifier"),
            Self::PermissionDenied { reason } => write!(f, "permission denied: {reason}"),
            Self::ReadOnlySession { reason } => write!(f, "read-only session: {reason}"),
            Self::UnsupportedCapability { capability } => {
                write!(f, "unsupported capability: {capability}")
            }
            Self::ProtocolError { code, message } => {
                write!(f, "protocol error ({code}): {message}")
            }
        }
    }
}

impl std::error::Error for SemanticClientError {}

fn validate_identifier(value: String) -> Result<String, SemanticClientError> {
    if value.is_empty()
        || value.len() > MAX_IDENTIFIER_LEN
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
    {
        return Err(SemanticClientError::InvalidIdentifier);
    }
    Ok(value)
}

/// Custom semantic DAP requests supported by `atto-debugger.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticDebugRequest {
    /// `atto/inspectAllocation`: inspect a single logical allocation.
    InspectAllocation {
        /// Logical allocation identifier.
        allocation_id: String,
    },
    /// `atto/inspectOwnership`: query ownership and borrow edges for a symbol or allocation.
    InspectOwnership {
        /// Target symbol name or allocation identifier.
        target: String,
    },
    /// `atto/inspectActorHeap`: inspect an actor's heap summary and allocations.
    InspectActorHeap {
        /// Actor identifier.
        actor_id: String,
    },
    /// `atto/inspectTenantVm`: inspect a TenantVM's actors and memory totals.
    InspectTenantVm {
        /// TenantVM identifier.
        tenant_vm_id: String,
    },
    /// `atto/explainMutationRejection`: ask why a mutation was rejected.
    ExplainMutationRejection {
        /// Operation name that was rejected.
        operation: String,
    },
}

#[derive(Serialize)]
struct DapRequestEnvelope<'a> {
    seq: u64,
    #[serde(rename = "type")]
    message_type: &'static str,
    command: &'static str,
    arguments: serde_json::Value,
    #[serde(rename = "tenantVmId")]
    tenant_vm_id: &'a str,
    #[serde(rename = "readOnly")]
    read_only: bool,
}

impl SemanticDebugRequest {
    /// Canonical DAP custom command name (`atto/*`).
    #[must_use]
    pub const fn command_name(&self) -> &'static str {
        match self {
            Self::InspectAllocation { .. } => "atto/inspectAllocation",
            Self::InspectOwnership { .. } => "atto/inspectOwnership",
            Self::InspectActorHeap { .. } => "atto/inspectActorHeap",
            Self::InspectTenantVm { .. } => "atto/inspectTenantVm",
            Self::ExplainMutationRejection { .. } => "atto/explainMutationRejection",
        }
    }

    /// Serialize this request into a canonical DAP JSON envelope bound to `policy`.
    pub fn to_dap_envelope(
        &self,
        seq: u64,
        policy: &SessionPolicy,
    ) -> Result<String, SemanticClientError> {
        let tenant_vm_id = validate_identifier(policy.tenant_vm_id.clone())?;
        let arguments = match self {
            Self::InspectAllocation { allocation_id } => {
                let id = validate_identifier(allocation_id.clone())?;
                serde_json::json!({ "allocationId": id, "tenantVmId": tenant_vm_id })
            }
            Self::InspectOwnership { target } => {
                let id = validate_identifier(target.clone())?;
                serde_json::json!({ "symbol": id, "tenantVmId": tenant_vm_id })
            }
            Self::InspectActorHeap { actor_id } => {
                let id = validate_identifier(actor_id.clone())?;
                serde_json::json!({ "actorId": id, "tenantVmId": tenant_vm_id })
            }
            Self::InspectTenantVm {
                tenant_vm_id: target_tenant,
            } => {
                let id = validate_identifier(target_tenant.clone())?;
                serde_json::json!({ "tenantVmId": id })
            }
            Self::ExplainMutationRejection { operation } => {
                let op = validate_identifier(operation.clone())?;
                serde_json::json!({ "operation": op, "tenantVmId": tenant_vm_id })
            }
        };

        let envelope = DapRequestEnvelope {
            seq,
            message_type: "request",
            command: self.command_name(),
            arguments,
            tenant_vm_id: &policy.tenant_vm_id,
            read_only: policy.read_only,
        };
        serde_json::to_string(&envelope).map_err(|_| SemanticClientError::InvalidJson)
    }
}

/// Summary of a single logical allocation for the Studio Memory Inspector panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllocationSummary {
    /// Logical allocation identifier.
    pub allocation_id: String,
    /// Owning actor identifier.
    pub owner_actor_id: String,
    /// Static or runtime AttoLang type name.
    pub type_name: String,
    /// Allocation size in bytes.
    pub size_bytes: u64,
    /// Logical memory region (e.g. `actor_heap`, `shared_immutable`).
    pub region: String,
    /// Whether the allocation is currently mutable.
    pub mutable: bool,
}

/// Optional physical memory slice returned only when `PhysicalRawMemoryRead` is supported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhysicalMemorySlice {
    /// Base address formatted as hexadecimal.
    pub base_address_hex: String,
    /// Number of bytes represented in `preview_hex`.
    pub byte_length: u64,
    /// Hex-encoded raw bytes.
    pub preview_hex: String,
}

/// Honest representation of optional physical raw memory state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum PhysicalMemoryState {
    /// Target backend advertised `PhysicalRawMemoryRead` and returned real bytes.
    Available(PhysicalMemorySlice),
    /// Target backend does not support `PhysicalRawMemoryRead`; no bytes are fabricated.
    UnsupportedCapability {
        /// Explicit explanation from the backend.
        reason: String,
    },
}

/// View model for the Atto Studio Memory Inspector panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemoryInspectorView {
    /// TenantVM scope of this snapshot.
    pub tenant_vm_id: String,
    /// Semantic allocations visible to the authorized session.
    pub allocations: Vec<AllocationSummary>,
    /// Optional raw memory view, explicitly capability-gated.
    pub physical_memory: PhysicalMemoryState,
}

/// Node in the Atto Studio Ownership Graph view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnershipNode {
    /// Stable node identifier.
    pub id: String,
    /// Display label (symbol or allocation).
    pub label: String,
    /// Node category (e.g. `owner`, `shared_borrow`, `mutable_borrow`, `actor`).
    pub kind: String,
}

/// Directed edge in the Atto Studio Ownership Graph view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnershipEdge {
    /// Source node identifier.
    pub from: String,
    /// Destination node identifier.
    pub to: String,
    /// Relationship kind (e.g. `owns`, `borrows_shared`, `borrows_mut`).
    pub relation: String,
}

/// View model for the Atto Studio Ownership Graph panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnershipGraphView {
    /// Root symbol or allocation queried.
    pub root_symbol: String,
    /// Graph nodes.
    pub nodes: Vec<OwnershipNode>,
    /// Directed ownership/borrow edges.
    pub edges: Vec<OwnershipEdge>,
}

/// Per-actor heap summary node for the Actor Heap tree view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorHeapNode {
    /// Actor identifier.
    pub actor_id: String,
    /// Execution state (e.g. `running`, `suspended`, `safepoint`).
    pub state: String,
    /// Total allocated bytes owned by this actor.
    pub allocated_bytes: u64,
    /// Number of live allocations owned by this actor.
    pub allocation_count: u64,
    /// Pending mailbox message depth.
    pub mailbox_depth: u64,
}

/// View model for the Atto Studio Actor Heap tree panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorHeapTreeView {
    /// TenantVM identifier.
    pub tenant_vm_id: String,
    /// Actors inside this TenantVM.
    pub actors: Vec<ActorHeapNode>,
}

/// Per-TenantVM node for the TenantVM tree panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantVmNode {
    /// TenantVM identifier.
    pub tenant_vm_id: String,
    /// Active actor count.
    pub actor_count: u64,
    /// Aggregate allocated bytes across actors.
    pub total_allocated_bytes: u64,
    /// Whether the debugger is attached read-only.
    pub read_only_attached: bool,
}

/// View model for the Atto Studio TenantVM tree panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TenantVmTreeView {
    /// Authorized TenantVM nodes.
    pub tenants: Vec<TenantVmNode>,
}

/// Structured explanation returned by `atto/explainMutationRejection`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MutationRejectionView {
    /// Operation that was rejected.
    pub operation: String,
    /// Canonical rejection error code (e.g. `READ_ONLY_SESSION`).
    pub error_code: String,
    /// Human-readable reason.
    pub reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SemanticResponseEnvelope {
    ok: bool,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    data: Option<serde_json::Value>,
}

/// Parse a bounded, fail-closed semantic protocol response envelope into `T`.
pub fn parse_semantic_response<T: DeserializeOwned>(raw: &str) -> Result<T, SemanticClientError> {
    if raw.len() > MAX_SEMANTIC_PAYLOAD_BYTES {
        return Err(SemanticClientError::PayloadTooLarge);
    }
    let envelope: SemanticResponseEnvelope =
        serde_json::from_str(raw).map_err(|_| SemanticClientError::InvalidJson)?;

    if !envelope.ok {
        let code = envelope
            .error_code
            .unwrap_or_else(|| "UNKNOWN_ERROR".to_string());
        let message = envelope
            .message
            .unwrap_or_else(|| "semantic debugger rejected request".to_string());
        return Err(match code.as_str() {
            "PERMISSION_DENIED" => SemanticClientError::PermissionDenied { reason: message },
            "READ_ONLY_SESSION" => SemanticClientError::ReadOnlySession { reason: message },
            "UNSUPPORTED_CAPABILITY" => SemanticClientError::UnsupportedCapability {
                capability: message,
            },
            _ => SemanticClientError::ProtocolError { code, message },
        });
    }

    let data = envelope.data.ok_or(SemanticClientError::InvalidJson)?;
    serde_json::from_value(data).map_err(|_| SemanticClientError::InvalidJson)
}

/// Parse a [`MemoryInspectorView`] response payload.
pub fn parse_memory_inspector_response(
    raw: &str,
) -> Result<MemoryInspectorView, SemanticClientError> {
    parse_semantic_response(raw)
}

/// Parse an [`OwnershipGraphView`] response payload.
pub fn parse_ownership_graph_response(
    raw: &str,
) -> Result<OwnershipGraphView, SemanticClientError> {
    parse_semantic_response(raw)
}

/// Parse an [`ActorHeapTreeView`] response payload.
pub fn parse_actor_heap_response(raw: &str) -> Result<ActorHeapTreeView, SemanticClientError> {
    parse_semantic_response(raw)
}

/// Parse a [`TenantVmTreeView`] response payload.
pub fn parse_tenant_vm_response(raw: &str) -> Result<TenantVmTreeView, SemanticClientError> {
    parse_semantic_response(raw)
}

/// Parse a [`MutationRejectionView`] response payload.
pub fn parse_mutation_rejection_response(
    raw: &str,
) -> Result<MutationRejectionView, SemanticClientError> {
    parse_semantic_response(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_canonical_dap_request_envelope_with_read_only_default() {
        let policy = SessionPolicy::read_only_for_tenant("tenant-alpha").unwrap();
        assert!(policy.read_only);
        let req = SemanticDebugRequest::InspectAllocation {
            allocation_id: "alloc-42".to_string(),
        };
        let encoded = req.to_dap_envelope(7, &policy).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(parsed["seq"], 7);
        assert_eq!(parsed["type"], "request");
        assert_eq!(parsed["command"], "atto/inspectAllocation");
        assert_eq!(parsed["tenantVmId"], "tenant-alpha");
        assert_eq!(parsed["readOnly"], true);
        assert_eq!(parsed["arguments"]["allocationId"], "alloc-42");
    }

    #[test]
    fn parses_memory_inspector_with_honest_unsupported_raw_memory() {
        let payload = r#"{
            "ok": true,
            "data": {
                "tenant_vm_id": "tenant-wasm",
                "allocations": [
                    {
                        "allocation_id": "alloc-1",
                        "owner_actor_id": "actor-main",
                        "type_name": "LedgerBuffer",
                        "size_bytes": 1024,
                        "region": "actor_heap",
                        "mutable": false
                    }
                ],
                "physical_memory": {
                    "status": "unsupported_capability",
                    "reason": "WASM backend does not expose PhysicalRawMemoryRead"
                }
            }
        }"#;
        let view = parse_memory_inspector_response(payload).unwrap();
        assert_eq!(view.tenant_vm_id, "tenant-wasm");
        assert_eq!(view.allocations.len(), 1);
        assert!(matches!(
            view.physical_memory,
            PhysicalMemoryState::UnsupportedCapability { .. }
        ));
    }

    #[test]
    fn parses_ownership_graph_and_actor_heap_views() {
        let graph_json = r#"{
            "ok": true,
            "data": {
                "root_symbol": "order_book",
                "nodes": [
                    { "id": "n1", "label": "actor-1", "kind": "actor" },
                    { "id": "n2", "label": "order_book", "kind": "owner" }
                ],
                "edges": [
                    { "from": "n1", "to": "n2", "relation": "owns" }
                ]
            }
        }"#;
        let graph = parse_ownership_graph_response(graph_json).unwrap();
        assert_eq!(graph.root_symbol, "order_book");
        assert_eq!(graph.edges.len(), 1);

        let heap_json = r#"{
            "ok": true,
            "data": {
                "tenant_vm_id": "tenant-1",
                "actors": [
                    {
                        "actor_id": "actor-1",
                        "state": "safepoint",
                        "allocated_bytes": 4096,
                        "allocation_count": 3,
                        "mailbox_depth": 1
                    }
                ]
            }
        }"#;
        let heap = parse_actor_heap_response(heap_json).unwrap();
        assert_eq!(heap.actors[0].allocation_count, 3);
    }

    #[test]
    fn fails_closed_on_permission_denied_read_only_and_unsupported_capability() {
        let denied = r#"{"ok":false,"error_code":"PERMISSION_DENIED","message":"cross-tenant access denied"}"#;
        assert_eq!(
            parse_tenant_vm_response(denied),
            Err(SemanticClientError::PermissionDenied {
                reason: "cross-tenant access denied".to_string()
            })
        );

        let ro = r#"{"ok":false,"error_code":"READ_ONLY_SESSION","message":"mutations disabled on live attach"}"#;
        assert_eq!(
            parse_mutation_rejection_response(ro),
            Err(SemanticClientError::ReadOnlySession {
                reason: "mutations disabled on live attach".to_string()
            })
        );

        let unsupported = r#"{"ok":false,"error_code":"UNSUPPORTED_CAPABILITY","message":"PhysicalRawMemoryRead"}"#;
        assert_eq!(
            parse_memory_inspector_response(unsupported),
            Err(SemanticClientError::UnsupportedCapability {
                capability: "PhysicalRawMemoryRead".to_string()
            })
        );
    }

    #[test]
    fn rejects_oversized_payload_and_invalid_identifier() {
        let huge = " ".repeat(MAX_SEMANTIC_PAYLOAD_BYTES + 1);
        assert_eq!(
            parse_tenant_vm_response(&huge),
            Err(SemanticClientError::PayloadTooLarge)
        );
        assert_eq!(
            SessionPolicy::read_only_for_tenant("bad tenant id"),
            Err(SemanticClientError::InvalidIdentifier)
        );
    }

    #[test]
    fn capability_manifest_distinguishes_core_from_optional_raw_memory() {
        let wasm_manifest = CapabilityManifest {
            core_semantic: vec![
                SemanticCapability::SemanticInspection,
                SemanticCapability::OwnershipGraph,
                SemanticCapability::ActorHeapTree,
                SemanticCapability::TenantVmTopology,
            ],
            optional_native: vec![],
        };
        assert!(wasm_manifest.supports(SemanticCapability::OwnershipGraph));
        assert!(!wasm_manifest.supports_physical_raw_memory());
    }
}
