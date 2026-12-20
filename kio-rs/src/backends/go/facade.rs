//! Pure Go realization of backend-neutral boundary facades.
//!
//! The catalog in this module consumes only the already-prepared semantic
//! boundary catalog. It neither scans `Package`/`Type` nor consults the Go
//! emitter's namespace occupancy. Each callable keeps its own nominal
//! snapshot, including retained snapshots, while completed shell and carrier
//! identities may be unioned after realization.
//!
//! Transparent newtype arguments remain terms until their declaration
//! binders are demanded. This is load-bearing for higher-kinded substitution,
//! for unused recursive arguments, and for collapsing one recursive `Both`
//! application as a whole instead of rendering a partially expanded shape.
//!
//! Names are selected before namespace validation. [`GoFacadeCatalog::claims`]
//! covers this module's package-level and field-level declarations, but does
//! not establish that the whole emitted package is collision-free. The
//! package compositor must merge these claims with runtime, emitter, source,
//! and stable-alias claims and validate that complete immutable inventory
//! before calling [`GoFacadeCatalog::render_declarations`].

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::sync::Arc;

use crate::ast::Role;
use crate::backends::boundary_facade::{
    BoundaryCallableHeadStage, BoundaryCallablePlan, BoundaryFacadeExecutionPlan,
    BoundaryFacadeExecutionUse, BoundaryFacadePlan, BoundaryFacadeSiteId, BoundaryFacadeSiteOwner,
    BoundaryHostBinding, BoundaryHostBindingOrigin, BoundaryHostTypeBinding,
    BoundaryNewtypePayloadPlan, BoundaryNewtypeSurface, BoundaryNominalDeclaration,
    BoundaryNominalDependencies, BoundaryNominalTypeParam, BoundaryPublicNewtypeInventoryEntry,
    CallableExecutionLayout, CallableExecutionStage, CallableSourceParamAdapter,
    CallableTypeStageAction, CallableValueStageLayout, FacadeBinder, FacadeBinderId, FacadeKind,
    FacadeShellId, FacadeUse, FacadeUseId, PreparedBodyFacade, PreparedBoundaryCallableSite,
    PreparedBoundaryCallableSites, QualifiedTypeName, SemanticKey,
};
use crate::backends::public_names::{PublicNameClaim, readable_role_adapter_identity};

use super::naming::{
    GoIdentifier, GoSemanticKeyRole, ScopeClaims, ShapeNames, ShapeRole, binary_shape,
    encode_semantic_key,
};

mod index;
use index::{GoIndexDeclarations, GoIndexType};

const UNIT_TYPE: &str = "Unit";
const ERASED_TYPE: &str = "Value";
const SUM_CARRIER_TYPE: &str = "KioSum";
const SUM_CASE_MARKER: &str = "kioCaseMarker";
const SUM_ROW_CONSTRAINT: &str = "kioSumRow";
const SUM_VALUE_ACCESSOR: &str = "Value";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GoDeclarationProvenance {
    Live,
    Retained { removed_at_version: u32 },
}

impl GoDeclarationProvenance {
    fn from_host_binding(origin: BoundaryHostBindingOrigin) -> Self {
        match origin {
            BoundaryHostBindingOrigin::Live => Self::Live,
            BoundaryHostBindingOrigin::Retained { removed_at_version } => {
                Self::Retained { removed_at_version }
            }
        }
    }

    fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::Live, _) | (_, Self::Live) => Self::Live,
            (
                Self::Retained {
                    removed_at_version: left,
                },
                Self::Retained {
                    removed_at_version: right,
                },
            ) => Self::Retained {
                removed_at_version: left.min(right),
            },
        }
    }

    fn removed_at_version(self) -> Option<u32> {
        match self {
            Self::Live => None,
            Self::Retained { removed_at_version } => Some(removed_at_version),
        }
    }
}

fn record_declaration_provenance<K: Clone + Ord>(
    provenance: &mut BTreeMap<K, GoDeclarationProvenance>,
    key: &K,
    incoming: GoDeclarationProvenance,
) {
    provenance
        .entry(key.clone())
        .and_modify(|existing| *existing = existing.join(incoming))
        .or_insert(incoming);
}

fn render_deprecation_comment(out: &mut String, removed_at_version: Option<u32>) {
    render_deprecation_comment_with_indent(out, removed_at_version, "");
}

fn render_deprecation_comment_with_indent(
    out: &mut String,
    removed_at_version: Option<u32>,
    indent: &str,
) {
    if let Some(version) = removed_at_version {
        writeln!(
            out,
            "{indent}// Deprecated: retained only for source compatibility with host declarations removed at signature v{version}."
        )
        .expect("writing to String cannot fail");
    }
}

/// Failure to realize one prepared semantic facade as Go syntax.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GoFacadeError {
    message: String,
}

impl GoFacadeError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for GoFacadeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for GoFacadeError {}

/// One rendered Go boundary type.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct GoType(String);

impl GoType {
    pub(crate) fn new(spelling: impl Into<String>) -> Self {
        Self(spelling.into())
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// Public host binders are hygienic ASCII identifiers in the realized type.
    pub(super) fn identifiers(&self) -> impl Iterator<Item = &str> {
        self.as_str()
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
    }

    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Display for GoType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Namespace scopes owned by the facade realization.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoFacadeScope {
    /// Go's one package-block namespace for types, functions, variables, and
    /// constants.
    Package,
    /// Exported fields of one generic product shell.
    ProductFields(FacadeShellId),
}

/// Fixed package declarations/reservations owned by the Go facade.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoFacadeSupportName {
    Unit,
    SumCarrier,
    SumCaseMarker,
    SumRowConstraint,
}

/// Role of one identity-derived newtype carrier name.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoCarrierNameRole {
    PublicType,
    BodyType,
}

/// Role of one package-level declaration derived from a sum key.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoSumKeyNameRole {
    SlotWitness,
    RowConstraint,
    PublicCase,
    PrivateCase,
    Constructor,
}

/// Role of one package-level declaration derived from a structural shell.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoShellNameRole {
    Shell,
    SumRow,
}

/// Semantic owner used while validating the facade's immutable claims.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoFacadeNameOwner {
    Support(GoFacadeSupportName),
    Shell {
        shell: FacadeShellId,
        role: GoShellNameRole,
    },
    ProductField {
        shell: FacadeShellId,
        key: SemanticKey,
    },
    SumKey {
        key: SemanticKey,
        role: GoSumKeyNameRole,
    },
    Carrier {
        name: QualifiedTypeName,
        role: GoCarrierNameRole,
    },
    ContextualSumRow {
        site: BoundaryFacadeSiteId,
        ordinal: u64,
    },
    Index {
        identity: String,
    },
}

pub(crate) type GoFacadeClaims = ScopeClaims<GoFacadeScope, GoIdentifier, GoFacadeNameOwner>;

/// Why a contextual facade use has the erased Go boundary type.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoErasureReason {
    Bottom,
    UnboundType,
    HigherKindedApplication,
    RolelessHost(QualifiedTypeName),
    Existential,
    RecursiveBoth(QualifiedTypeName),
}

/// Exact source arena and use ID behind a contextual facade cursor.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct GoFacadeUseSource {
    arena: GoFacadeArenaId,
    use_id: FacadeUseId,
}

impl GoFacadeUseSource {
    pub(crate) fn arena(&self) -> &GoFacadeArenaId {
        &self.arena
    }

    pub(crate) fn use_id(&self) -> FacadeUseId {
        self.use_id
    }
}

/// Site-local semantic arena identity.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoFacadeArenaId {
    Root,
    TransparentPayload(QualifiedTypeName),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum GoFacadeTerm {
    Use {
        source: GoFacadeUseSource,
        substitutions: Arc<BTreeMap<FacadeBinderId, GoFacadeContext>>,
    },
    Erased(GoErasureReason),
    Index(GoIndexType),
    Native(GoType),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct GoFacadeContext {
    term: Arc<GoFacadeTerm>,
    typed_stages: bool,
    next_index: usize,
}

impl GoFacadeContext {
    fn use_in(
        arena: GoFacadeArenaId,
        use_id: FacadeUseId,
        substitutions: Arc<BTreeMap<FacadeBinderId, GoFacadeContext>>,
        typed_stages: bool,
        next_index: usize,
    ) -> Self {
        Self {
            term: Arc::new(GoFacadeTerm::Use {
                source: GoFacadeUseSource { arena, use_id },
                substitutions,
            }),
            typed_stages,
            next_index,
        }
    }

    fn erased(reason: GoErasureReason) -> Self {
        Self {
            term: Arc::new(GoFacadeTerm::Erased(reason)),
            typed_stages: false,
            next_index: 0,
        }
    }
}

/// Cursor-local expansion state. Unlike [`GoFacadeContext`], this never
/// participates in semantic identity or deterministic row ordering.
#[derive(Clone, Debug)]
struct GoFacadeTraversal {
    context: GoFacadeContext,
    bound_args: Arc<BTreeMap<FacadeBinderId, GoFacadeTraversal>>,
    active_newtypes: Arc<Vec<QualifiedTypeName>>,
}

impl GoFacadeTraversal {
    fn erased(reason: GoErasureReason, active_newtypes: Arc<Vec<QualifiedTypeName>>) -> Self {
        Self {
            context: GoFacadeContext::erased(reason),
            bound_args: Arc::new(BTreeMap::new()),
            active_newtypes,
        }
    }

    fn same_conversion_use(&self, other: &Self) -> bool {
        self.context == other.context
            && self.active_newtypes == other.active_newtypes
            && self.bound_args.len() == other.bound_args.len()
            && self.bound_args.iter().zip(other.bound_args.iter()).all(
                |((left_id, left), (right_id, right))| {
                    left_id == right_id && left.same_conversion_use(right)
                },
            )
    }
}

/// Declaration-owned public skin and private canonical body envelope.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct GoNewtypeCarrier {
    name: QualifiedTypeName,
    public_type: GoIdentifier,
    body_type: GoIdentifier,
    parameter_kinds: Vec<String>,
    identity_field: GoIdentifier,
    value_accessor: GoIdentifier,
    transparent_body: bool,
}

impl GoNewtypeCarrier {
    #[cfg(test)]
    fn new(name: &QualifiedTypeName) -> Result<Self, GoFacadeError> {
        Self::with_parameters(name, &[], None)
    }

    fn with_parameters(
        name: &QualifiedTypeName,
        parameters: &[BoundaryNominalTypeParam],
        allocated_name: Option<&str>,
    ) -> Result<Self, GoFacadeError> {
        let frame = encode_qualified_type_frame(name);
        Ok(Self {
            name: name.clone(),
            public_type: go_identifier(
                allocated_name.map_or_else(|| format!("KioNewtype_{frame}"), str::to_owned),
            )?,
            body_type: go_identifier(format!("kioNewtypeBody_{frame}"))?,
            parameter_kinds: parameters
                .iter()
                .map(|parameter| index::kind_key(parameter.kind()))
                .collect(),
            identity_field: go_identifier(format!("kioNewtypeMarker_{frame}"))?,
            value_accessor: go_identifier("kioNominalPayload".to_owned())?,
            transparent_body: false,
        })
    }

    pub(crate) fn name(&self) -> &QualifiedTypeName {
        &self.name
    }

    pub(crate) fn is_nullary(&self) -> bool {
        self.parameter_kinds.is_empty()
    }

    pub(crate) fn public_type(&self) -> &GoIdentifier {
        &self.public_type
    }

    /// Nongeneric storage used by erased Kio constructors and projectors.
    pub(crate) fn storage_type(&self) -> &GoIdentifier {
        &self.body_type
    }

    #[cfg(test)]
    pub(crate) fn value_accessor(&self) -> &GoIdentifier {
        &self.value_accessor
    }

    fn applied_type(&self, indices: &[GoIndexType]) -> Result<GoType, GoFacadeError> {
        if indices.len() != self.parameter_kinds.len() {
            return Err(GoFacadeError::new(
                "nominal skin index arity differs from its declaration",
            ));
        }
        for (index, expected) in indices.iter().zip(&self.parameter_kinds) {
            if index::kind_key(&index.kind) != *expected {
                return Err(GoFacadeError::new(
                    "nominal skin index kind differs from its declaration",
                ));
            }
        }
        let arguments = if indices.is_empty() {
            String::new()
        } else {
            format!(
                "[{}]",
                indices
                    .iter()
                    .map(|index| index.ty.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        Ok(GoType::new(format!("{}{arguments}", self.public_type)))
    }

    pub(crate) fn render_out(&self, boundary_type: &GoType, value: &str, host: &str) -> String {
        let value = format!("kioDeferredBodyValue({host}, {value})");
        if self.transparent_body {
            format!("{boundary_type}{{body: {value}}}")
        } else {
            format!("{boundary_type}{{body: ({value}).({})}}", self.body_type)
        }
    }

    pub(crate) fn render_in(&self, value: &str) -> String {
        format!("({value}).body")
    }

    #[cfg(test)]
    fn render_declaration(&self, out: &mut String) {
        self.render_declaration_with_provenance(out, GoDeclarationProvenance::Live);
    }

    fn render_declaration_with_provenance(
        &self,
        out: &mut String,
        provenance: GoDeclarationProvenance,
    ) {
        render_deprecation_comment(out, provenance.removed_at_version());
        let parameters = if self.parameter_kinds.is_empty() {
            String::new()
        } else {
            format!(
                "[{}]",
                self.parameter_kinds
                    .iter()
                    .enumerate()
                    .map(|(index, kind)| format!("I{index} KioIndexKind_{kind}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        writeln!(out, "type {}{parameters} struct {{", self.public_type)
            .expect("writing to String cannot fail");
        let identity = if self.parameter_kinds.is_empty() {
            "struct{}".to_owned()
        } else {
            format!(
                "func({})",
                (0..self.parameter_kinds.len())
                    .map(|index| format!("I{index}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        writeln!(out, "\t{} [0]{identity}", self.identity_field)
            .expect("writing to String cannot fail");
        // The interface zero has no nominal body. A constructed body can itself carry nil.
        writeln!(out, "\tbody any").expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
        if self.transparent_body {
            return;
        }
        writeln!(out, "type {} struct {{ value any }}\n", self.body_type)
            .expect("writing to String cannot fail");
        writeln!(
            out,
            "func (value {}) {}() any {{",
            self.body_type, self.value_accessor
        )
        .expect("writing to String cannot fail");
        writeln!(out, "\treturn value.value").expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct GoSumKey {
    key: SemanticKey,
    slot_witness: GoIdentifier,
    slot_acceptor: GoIdentifier,
    row_constraint: GoIdentifier,
    public_case: GoIdentifier,
    private_case: GoIdentifier,
    case_marker: GoIdentifier,
    constructor: GoIdentifier,
}

impl GoSumKey {
    fn named(key: &SemanticKey, names: &ShapeNames) -> Result<Self, GoFacadeError> {
        let encoded = go_identifier(encode_semantic_key(GoSemanticKeyRole::SumArm, key))?;
        let [case, constructor] = names.arm_names(encoded.as_str());
        Ok(Self {
            key: key.clone(),
            slot_witness: go_identifier(format!("kioSum_{encoded}_Slot"))?,
            slot_acceptor: go_identifier(format!("kioSum_{encoded}_SlotAccept"))?,
            row_constraint: go_identifier(format!("kioSum_{encoded}_Row"))?,
            public_case: go_identifier(case)?,
            private_case: go_identifier(format!("kioSum_{encoded}_CaseValue"))?,
            case_marker: go_identifier(format!("kioSum_{encoded}_CaseMarker"))?,
            constructor: go_identifier(constructor)?,
        })
    }

    #[cfg(test)]
    fn render_declaration(&self, out: &mut String) {
        self.render_declaration_with_provenance(out, GoDeclarationProvenance::Live);
    }

    fn render_declaration_with_provenance(
        &self,
        out: &mut String,
        provenance: GoDeclarationProvenance,
    ) {
        render_deprecation_comment(out, provenance.removed_at_version());
        writeln!(out, "type {}[P any] struct {{}}\n", self.slot_witness)
            .expect("writing to String cannot fail");
        writeln!(
            out,
            "func ({}[P]) {}(P) {{}}\n",
            self.slot_witness, self.slot_acceptor
        )
        .expect("writing to String cannot fail");
        writeln!(out, "type {}[R, P any] interface {{", self.row_constraint)
            .expect("writing to String cannot fail");
        writeln!(out, "\t{SUM_ROW_CONSTRAINT}[R]").expect("writing to String cannot fail");
        writeln!(out, "\t{}(P)", self.slot_acceptor).expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
        render_deprecation_comment(out, provenance.removed_at_version());
        writeln!(out, "type {}[R, P any] interface {{", self.public_case)
            .expect("writing to String cannot fail");
        writeln!(out, "\t{SUM_CASE_MARKER}").expect("writing to String cannot fail");
        writeln!(out, "\t{}(R)", self.case_marker).expect("writing to String cannot fail");
        render_deprecation_comment_with_indent(out, provenance.removed_at_version(), "\t");
        writeln!(out, "\t{SUM_VALUE_ACCESSOR}() P").expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
        render_deprecation_comment(out, provenance.removed_at_version());
        writeln!(
            out,
            "type {}[R, P any] struct {{ value P }}\n",
            self.private_case
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "func ({}[R, P]) kioCaseMarker() {{}}\n",
            self.private_case
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "func ({}[R, P]) {}(R) {{}}\n",
            self.private_case, self.case_marker
        )
        .expect("writing to String cannot fail");
        render_deprecation_comment(out, provenance.removed_at_version());
        writeln!(
            out,
            "func (value {}[R, P]) {SUM_VALUE_ACCESSOR}() P {{",
            self.private_case
        )
        .expect("writing to String cannot fail");
        writeln!(out, "\treturn value.value").expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
        render_deprecation_comment(out, provenance.removed_at_version());
        writeln!(
            out,
            "func {}[R {}[R, P], P any](value P) {SUM_CARRIER_TYPE}[R] {{",
            self.constructor, self.row_constraint
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "\treturn {SUM_CARRIER_TYPE}[R]{{stored: {}[R, P]{{value: value}}}}",
            self.private_case
        )
        .expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
    }
}

/// One reachable generic structural shell and all fixed Go spellings derived
/// from its semantic identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct GoFacadeShell {
    id: FacadeShellId,
    name: GoIdentifier,
    row_name: Option<GoIdentifier>,
    index_name: String,
    fields: Vec<GoIdentifier>,
    sum_keys: Vec<GoSumKey>,
}

impl GoFacadeShell {
    #[cfg(test)]
    fn new(id: &FacadeShellId) -> Result<Self, GoFacadeError> {
        let names = super::naming::value_claims(id)
            .map(|claim| (claim.id, claim.preferred))
            .collect();
        Self::named(id, &ShapeNames::allocated(&names))
    }

    fn named(id: &FacadeShellId, names: &ShapeNames) -> Result<Self, GoFacadeError> {
        let binary = binary_shape(id);
        let name = go_identifier(if binary {
            id.encode_public()
        } else {
            names.name(id, ShapeRole::Value)
        })?;
        let mut fields = Vec::new();
        let mut sum_keys = Vec::new();
        match id.kind() {
            FacadeKind::Product => {
                for key in id.ordered_keys() {
                    fields.push(go_identifier(encode_semantic_key(
                        GoSemanticKeyRole::ProductField,
                        key,
                    ))?);
                }
            }
            FacadeKind::Sum => {
                for key in id.ordered_keys() {
                    sum_keys.push(GoSumKey::named(key, names)?);
                }
            }
        }
        let row_name = match id.kind() {
            FacadeKind::Product => None,
            FacadeKind::Sum if binary => Some(go_identifier("SumRow".into())?),
            FacadeKind::Sum => Some(name.clone()),
        };
        Ok(Self {
            id: id.clone(),
            name,
            row_name,
            index_name: names.name(id, ShapeRole::Index),
            fields,
            sum_keys,
        })
    }

    pub(crate) fn id(&self) -> &FacadeShellId {
        &self.id
    }

    #[cfg(test)]
    pub(crate) fn name(&self) -> &GoIdentifier {
        &self.name
    }

    #[cfg(test)]
    pub(crate) fn row_name(&self) -> Option<&GoIdentifier> {
        self.row_name.as_ref()
    }

    pub(crate) fn fields(&self) -> &[GoIdentifier] {
        &self.fields
    }

    /// Only the positional binary sum has a standalone Go value alias.
    /// Every other sum is directly expressible as KioSum applied to its row.
    fn standalone_value_name(&self) -> Option<&GoIdentifier> {
        (self.id.kind() == FacadeKind::Product || binary_shape(&self.id)).then_some(&self.name)
    }

    fn application(&self, arguments: &[GoType]) -> Result<GoType, GoFacadeError> {
        if arguments.len() != self.id.ordered_keys().len() {
            return Err(GoFacadeError::new(format!(
                "Go facade shell {} expected {} arguments, got {}",
                self.name,
                self.id.ordered_keys().len(),
                arguments.len()
            )));
        }
        if let Some(name) = self.standalone_value_name() {
            Ok(GoType::new(apply_go_type(name.as_str(), arguments)))
        } else {
            let row = self.concrete_row_type(arguments)?;
            Ok(GoType::new(format!("{SUM_CARRIER_TYPE}[{row}]")))
        }
    }

    fn concrete_row_type(&self, arguments: &[GoType]) -> Result<GoType, GoFacadeError> {
        let row = self
            .row_name
            .as_ref()
            .ok_or_else(|| GoFacadeError::new("a product shell has no concrete sum-row type"))?;
        if arguments.len() != self.sum_keys.len() {
            return Err(GoFacadeError::new(format!(
                "Go sum shell {} expected {} row arguments, got {}",
                self.name,
                self.sum_keys.len(),
                arguments.len()
            )));
        }
        Ok(GoType::new(apply_go_type(row.as_str(), arguments)))
    }
}

fn go_identifier(spelling: String) -> Result<GoIdentifier, GoFacadeError> {
    GoIdentifier::new(spelling).map_err(|error| GoFacadeError::new(error.to_string()))
}

fn apply_go_type(head: &str, arguments: &[GoType]) -> String {
    if arguments.is_empty() {
        head.to_owned()
    } else {
        format!(
            "{head}[{}]",
            arguments
                .iter()
                .map(GoType::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn encode_qualified_type_frame(name: &QualifiedTypeName) -> String {
    let mut encoded = format!("M{}_", name.module_segments().len());
    for segment in name.module_segments() {
        write_identity_component(&mut encoded, 'C', segment);
    }
    write_identity_component(&mut encoded, 'N', name.name());
    encoded
}

/// Package-root Go type parameters for exact host-owned declarations.
///
/// Canonical shared-plan order fixes the type argument order. Only live nullary
/// bindings introduce a lexical type parameter; its spelling is local to Go.
#[derive(Clone, Debug, Default)]
pub(super) struct GoHostBindingPlan {
    parameters: Vec<GoHostBindingParameter>,
    exact_types: BTreeMap<QualifiedTypeName, GoType>,
    role_adapters: BTreeMap<QualifiedTypeName, GoRoleAdapter>,
    parametric_carriers: BTreeMap<QualifiedTypeName, GoHostTypeCarrier>,
    retained_types: BTreeMap<QualifiedTypeName, GoRetainedHostType>,
    nominal_names: BTreeMap<QualifiedTypeName, String>,
    index_names: Arc<BTreeMap<QualifiedTypeName, String>>,
    shape_names: ShapeNames,
}

#[derive(Clone, Debug)]
pub(super) struct GoHostBindingParameter {
    pub(super) name: GoIdentifier,
    pub(super) constraint: &'static str,
}

#[derive(Clone, Debug)]
pub(crate) struct GoRoleAdapter {
    name: QualifiedTypeName,
    boundary_type: GoType,
    internal_type: GoType,
    convert_in: GoIdentifier,
    convert_out: GoIdentifier,
}

pub(crate) struct GoHostPreparation<'a> {
    pub(crate) name: &'a QualifiedTypeName,
    pub(crate) spelling: String,
    pub(crate) boundary_type: GoType,
    pub(crate) index_type: GoType,
    pub(crate) role_adapter: Option<&'a GoRoleAdapter>,
    pub(crate) carrier: Option<&'a GoHostTypeCarrier>,
    pub(crate) indices: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct GoHostTypeCarrier {
    name: QualifiedTypeName,
    arity: usize,
    kinds: Vec<crate::ast::Kind>,
    public_type: GoIdentifier,
    identity_field: GoIdentifier,
    from_native: GoIdentifier,
    provenance: GoDeclarationProvenance,
}

impl GoHostTypeCarrier {
    fn new(
        name: &QualifiedTypeName,
        kinds: Vec<crate::ast::Kind>,
        provenance: GoDeclarationProvenance,
        names: &BTreeMap<String, String>,
    ) -> Result<Self, GoFacadeError> {
        let frame = encode_qualified_type_frame(name);
        let [carrier, native] =
            super::history::host_carrier_claims(&name.module_segments().join("/"), name.name());
        let allocated = |claim: crate::backends::public_names::PublicNameClaim| {
            names.get(&claim.id).cloned().unwrap_or(claim.preferred)
        };
        Ok(Self {
            name: name.clone(),
            arity: kinds.len(),
            kinds,
            public_type: go_identifier(allocated(carrier))?,
            identity_field: go_identifier(format!("kioHostTypeMarker_{frame}"))?,
            from_native: go_identifier(allocated(native))?,
            provenance,
        })
    }

    pub(crate) fn name(&self) -> &QualifiedTypeName {
        &self.name
    }

    pub(crate) fn public_type(&self) -> &GoIdentifier {
        &self.public_type
    }

    pub(crate) fn native_constructor(&self) -> &GoIdentifier {
        &self.from_native
    }

    pub(super) fn applied_type(&self, arguments: &[GoType]) -> Result<GoType, GoFacadeError> {
        if arguments.len() != self.arity {
            return Err(GoFacadeError::new(format!(
                "Go host carrier {}.{} expected {} arguments, got {}",
                self.name.module_segments().join("."),
                self.name.name(),
                self.arity,
                arguments.len()
            )));
        }
        Ok(GoType::new(apply_go_type(
            self.public_type.as_str(),
            arguments,
        )))
    }

    pub(crate) fn render_in(&self, value: &str) -> String {
        format!("({value}).UnsafeNative()")
    }

    pub(crate) fn render_out(&self, boundary_type: &GoType, value: &str, host: &str) -> String {
        format!("{boundary_type}{{value: kioDeferredBodyValue({host}, {value})}}")
    }

    fn render_declaration(&self, out: &mut String) {
        let declaration = index::bracketed(
            &self
                .kinds
                .iter()
                .enumerate()
                .map(|(position, kind)| match kind {
                    crate::ast::Kind::Star => format!("T{position} any"),
                    _ => format!("T{position} KioIndexKind_{}", index::kind_key(kind)),
                })
                .collect::<Vec<_>>(),
        );
        let arguments = go_type_parameter_use(self.arity);
        render_deprecation_comment(out, self.provenance.removed_at_version());
        writeln!(out, "type {}{declaration} struct {{", self.public_type)
            .expect("writing to String cannot fail");
        let phantom = (0..self.arity)
            .map(|index| format!("T{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(out, "\t{} [0]func({phantom})", self.identity_field)
            .expect("writing to String cannot fail");
        writeln!(out, "\tvalue any\n}}\n").expect("writing to String cannot fail");
        render_deprecation_comment(out, self.provenance.removed_at_version());
        writeln!(
            out,
            "func {}{declaration}(value any) {}{arguments} {{",
            self.from_native, self.public_type
        )
        .expect("writing to String cannot fail");
        writeln!(
            out,
            "\treturn {}{arguments}{{value: value}}\n}}\n",
            self.public_type
        )
        .expect("writing to String cannot fail");
        render_deprecation_comment(out, self.provenance.removed_at_version());
        writeln!(
            out,
            "func (value {}{arguments}) UnsafeNative() any {{\n\treturn value.value\n}}\n",
            self.public_type
        )
        .expect("writing to String cannot fail");
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GoRetainedHostType {
    name: QualifiedTypeName,
    public_type: GoIdentifier,
    identity_field: GoIdentifier,
    removed_at_version: u32,
}

impl GoRetainedHostType {
    fn new(name: &QualifiedTypeName, removed_at_version: u32) -> Result<Self, GoFacadeError> {
        let frame = encode_qualified_type_frame(name);
        Ok(Self {
            name: name.clone(),
            public_type: go_identifier(format!("KioHost_{frame}"))?,
            identity_field: go_identifier(format!("kioDeprecatedHostTypeMarker_{frame}"))?,
            removed_at_version,
        })
    }

    pub(crate) fn name(&self) -> &QualifiedTypeName {
        &self.name
    }

    pub(crate) fn public_type(&self) -> &GoIdentifier {
        &self.public_type
    }

    fn render_declaration(&self, out: &mut String) {
        render_deprecation_comment(out, Some(self.removed_at_version));
        writeln!(out, "type {} struct {{", self.public_type)
            .expect("writing to String cannot fail");
        writeln!(out, "\t{} [0]struct{{}}", self.identity_field)
            .expect("writing to String cannot fail");
        writeln!(out, "}}\n").expect("writing to String cannot fail");
    }
}

impl GoRoleAdapter {
    pub(crate) fn name(&self) -> &QualifiedTypeName {
        &self.name
    }

    pub(crate) fn boundary_type(&self) -> &GoType {
        &self.boundary_type
    }

    pub(crate) fn internal_type(&self) -> &GoType {
        &self.internal_type
    }

    pub(crate) fn convert_in(&self) -> &GoIdentifier {
        &self.convert_in
    }

    pub(crate) fn convert_out(&self) -> &GoIdentifier {
        &self.convert_out
    }
}

fn host_parameter_names<'a>(
    bindings: impl IntoIterator<Item = &'a BoundaryHostBinding>,
    blocked: BTreeSet<String>,
) -> Vec<String> {
    // These binder families are appended to root parameters in public aliases
    // and native type applications.
    let generated = |name: &str| {
        ["KioI", "KioT"].iter().any(|prefix| {
            name.strip_prefix(prefix).is_some_and(|tail| {
                !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
    };
    let bindings = bindings
        .into_iter()
        .filter(|binding| {
            binding.type_params().is_empty()
                && binding.origin()
                    == crate::backends::boundary_facade::BoundaryHostBindingOrigin::Live
        })
        .map(|binding| {
            let name = binding.name();
            (name, super::history::host_type_component(name.name()))
        })
        .collect::<Vec<_>>();
    crate::backends::public_names::lexical_parameter_names(&bindings, blocked, generated, |name| {
        name.module_segments()
            .iter()
            .map(|segment| super::history::host_type_component(segment))
            .collect()
    })
}

impl GoHostBindingPlan {
    #[cfg(feature = "cli")]
    pub(super) fn add_checked_declarations(
        &mut self,
        nominals: &BoundaryNominalDependencies,
    ) -> Result<(), GoFacadeError> {
        for (name, declaration) in nominals.declarations() {
            let BoundaryNominalDeclaration::HostType { type_params, .. } = declaration else {
                continue;
            };
            if type_params.is_empty() {
                self.exact_types.insert(
                    name.clone(),
                    GoType::new(format!("KioHost_{}", encode_qualified_type_frame(name))),
                );
            } else {
                self.parametric_carriers.insert(
                    name.clone(),
                    GoHostTypeCarrier::new(
                        name,
                        type_params
                            .iter()
                            .map(|parameter| parameter.kind().clone())
                            .collect(),
                        GoDeclarationProvenance::Live,
                        &BTreeMap::new(),
                    )?,
                );
            }
        }
        Ok(())
    }

    /// Apply the written source arguments in the Go declaration's own native
    /// or index positions. Only an equal resulting facade can name this use.
    pub(crate) fn source_alias_arguments(
        &self,
        alias: &crate::backends::boundary_facade::PreparedBoundaryAlias,
        use_: &crate::backends::boundary_facade::BoundaryAliasUse,
        arguments: &[crate::backends::boundary_facade::CanonicalAliasArgument],
        occurrence: &GoFacadeUseRef<'_, '_>,
    ) -> Result<Option<(Vec<String>, GoType)>, GoFacadeError> {
        let (declaration, _, generic) = self.alias_site(alias)?;
        let mut rendered = self
            .parameters_for(&generic)
            .map(|parameter| parameter.name.to_string())
            .collect::<Vec<_>>();
        if arguments.is_empty() {
            return Ok(Some((rendered, generic)));
        }
        let mut selected = Vec::new();
        for (index, (binder, argument)) in alias.binders().zip(arguments).enumerate() {
            let argument_site = GoFacadeSite::prepare_value(
                self,
                &argument.facade,
                &argument.execution,
                &argument.nominals,
                &argument.transparent_payloads,
                false,
            )?;
            let mut ambient = Vec::new();
            for (local, (_, outer)) in argument.binders.iter().zip(&use_.scope) {
                let value = occurrence
                    .site
                    .resolve_bound_traversal(&occurrence.traversal, *outer)?;
                let term = value.context.term.as_ref();
                if matches!(term, GoFacadeTerm::Use { .. }) {
                    return Ok(None);
                }
                ambient.push((*local, term.clone()));
            }
            let value = argument_site.alias_root_with_terms(ambient)?;
            let kind = &alias.plan.binder(binder).kind;
            let term = if declaration.native_type_parameter(index, kind) {
                let ty = value.boundary_type()?;
                rendered.push(ty.to_string());
                GoFacadeTerm::Native(ty)
            } else {
                let Some(ty) = value.index_type()? else {
                    return Ok(None);
                };
                rendered.push(ty.to_string());
                GoFacadeTerm::Index(GoIndexType {
                    ty,
                    kind: kind.clone(),
                })
            };
            selected.push((binder, term));
        }
        let instantiated = declaration
            .alias_root_with_terms(selected)?
            .boundary_type()?;
        Ok(Some((rendered, instantiated)))
    }
    pub(crate) fn alias_site<'alias>(
        &self,
        alias: &'alias crate::backends::boundary_facade::PreparedBoundaryAlias,
    ) -> Result<(GoFacadeSite<'alias>, GoBodyRequirements, GoType), GoFacadeError> {
        let mut site = GoFacadeSite::prepare_value(
            self,
            &alias.plan,
            &alias.execution,
            &alias.nominals,
            &alias.transparent_payloads,
            false,
        )?;
        if alias.binders().len() != 0 {
            let mut selected = GoReachability::default();
            let root = site
                .alias_root_with_selection(alias.binders(), false)?
                .traversal;
            site.render_context(&root, &mut selected)?;
            site.carrier_parameters = selected.carrier_parameters;
        }
        let root = site.alias_root(alias.binders())?.traversal;
        let mut reachable = GoReachability::default();
        let native = site
            .complete_type_with_reachability(&root, &mut reachable)?
            .ty;
        site.local_sum_rows = std::mem::take(&mut reachable.contextual_sums);
        Ok((site, GoBodyRequirements(reachable), native))
    }

    fn preparation<'a>(
        &'a self,
        binding: &'a BoundaryHostBinding,
        declarations: &mut GoIndexDeclarations,
    ) -> Result<GoHostPreparation<'a>, GoFacadeError> {
        let carrier = self.parametric_carrier(binding.name());
        let native = self.exact_type(binding.name());
        let kind =
            binding
                .type_params()
                .iter()
                .rev()
                .fold(crate::ast::Kind::Star, |result, parameter| {
                    crate::ast::Kind::Arrow(Box::new(parameter.kind().clone()), Box::new(result))
                });
        let mut index = declarations.nominal(
            binding.name(),
            &self.index_names,
            kind,
            native,
            GoDeclarationProvenance::from_host_binding(binding.origin()),
        )?;
        let mut indices = Vec::new();
        let mut arguments = Vec::new();
        for (position, parameter) in binding.type_params().iter().enumerate() {
            let name = format!("KioI{position}");
            let argument = GoIndexType {
                ty: GoType::new(&name),
                kind: parameter.kind().clone(),
            };
            indices.push((name, declarations.kind(parameter.kind())?));
            arguments.push(argument.ty.clone());
            index = declarations.apply(index, argument)?;
        }
        let boundary_type = match carrier {
            Some(carrier) => carrier.applied_type(&arguments)?,
            None => native
                .expect("a nullary host binding owns its exact type")
                .clone(),
        };
        let identity =
            readable_role_adapter_identity(binding.name().module_segments(), binding.name().name())
                .unwrap_or_else(|| encode_qualified_type_frame(binding.name()));
        Ok(GoHostPreparation {
            name: binding.name(),
            spelling: format!("Host_{identity}"),
            boundary_type,
            index_type: index.ty,
            role_adapter: self.role_adapter(binding.name()),
            carrier,
            indices,
        })
    }

    fn prepare<'a>(
        bindings: impl IntoIterator<Item = &'a BoundaryHostBinding>,
        names: &BTreeMap<String, String>,
        host_methods: &super::history::HostMethods,
        parameter_names: impl IntoIterator<Item = String>,
    ) -> Result<Self, GoFacadeError> {
        let mut plan = Self::default();
        let mut parameter_names = parameter_names.into_iter();
        for binding in bindings {
            let provenance = GoDeclarationProvenance::from_host_binding(binding.origin());
            if !binding.type_params().is_empty() {
                let carrier = GoHostTypeCarrier::new(
                    binding.name(),
                    binding
                        .type_params()
                        .iter()
                        .map(|parameter| parameter.kind().clone())
                        .collect(),
                    provenance,
                    names,
                )?;
                if plan
                    .parametric_carriers
                    .insert(binding.name().clone(), carrier)
                    .is_some()
                {
                    return Err(GoFacadeError::new(
                        "one parametric Go host carrier occurred more than once",
                    ));
                }
                continue;
            }
            if let Some(removed_at_version) = provenance.removed_at_version() {
                // Go has no optional/default type argument. Per
                // `specs/backends/go.md` § Host-type removal cannot preserve
                // generic arity, history keeps a deprecated concrete nominal
                // instead of making this a current package-root selection.
                let retained = GoRetainedHostType::new(binding.name(), removed_at_version)?;
                if plan
                    .exact_types
                    .insert(
                        binding.name().clone(),
                        GoType::new(retained.public_type().as_str()),
                    )
                    .is_some()
                    || plan
                        .retained_types
                        .insert(binding.name().clone(), retained)
                        .is_some()
                {
                    return Err(GoFacadeError::new(
                        "one retained Go host type occurred more than once",
                    ));
                }
                continue;
            }
            let name = go_identifier(parameter_names.next().expect("live Go binding parameter"))?;
            let boundary_type = GoType::new(name.as_str());
            if plan
                .exact_types
                .insert(binding.name().clone(), boundary_type)
                .is_some()
            {
                return Err(GoFacadeError::new(
                    "one exact Go host binding occurred more than once",
                ));
            }
            plan.parameters.push(GoHostBindingParameter {
                name,
                constraint: "any",
            });
            if let BoundaryHostTypeBinding::Role(role) = binding.binding() {
                let [to_kio, from_kio] = host_methods.role_names(
                    &binding.name().module_segments().join("/"),
                    binding.name().name(),
                );
                let adapter = GoRoleAdapter {
                    name: binding.name().clone(),
                    boundary_type: plan.exact_types[binding.name()].clone(),
                    internal_type: GoType::new(go_role_type(role)),
                    convert_in: go_identifier(to_kio)?,
                    convert_out: go_identifier(from_kio)?,
                };
                if plan
                    .role_adapters
                    .insert(binding.name().clone(), adapter)
                    .is_some()
                {
                    return Err(GoFacadeError::new(
                        "one Go role adapter occurred more than once",
                    ));
                }
            }
        }
        Ok(plan)
    }

    fn exact_type(&self, name: &QualifiedTypeName) -> Option<&GoType> {
        self.exact_types.get(name)
    }

    fn role_adapter(&self, name: &QualifiedTypeName) -> Option<&GoRoleAdapter> {
        self.role_adapters.get(name)
    }

    fn role_adapters(&self) -> impl ExactSizeIterator<Item = &GoRoleAdapter> {
        self.role_adapters.values()
    }

    fn parametric_carrier(&self, name: &QualifiedTypeName) -> Option<&GoHostTypeCarrier> {
        self.parametric_carriers.get(name)
    }

    fn parametric_carriers(&self) -> impl ExactSizeIterator<Item = &GoHostTypeCarrier> {
        self.parametric_carriers.values()
    }

    fn retained_types(&self) -> impl ExactSizeIterator<Item = &GoRetainedHostType> {
        self.retained_types.values()
    }

    pub(super) fn parameters(&self) -> &[GoHostBindingParameter] {
        &self.parameters
    }

    fn parameters_for(&self, native: &GoType) -> impl Iterator<Item = &GoHostBindingParameter> {
        let used = native.identifiers().collect::<BTreeSet<_>>();
        self.parameters
            .iter()
            .filter(move |parameter| used.contains(parameter.name.as_str()))
    }

    fn declaration(&self) -> String {
        if self.parameters.is_empty() {
            return String::new();
        }
        format!(
            "[{}]",
            self.parameters
                .iter()
                .map(|parameter| format!("{} {}", parameter.name, parameter.constraint))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    fn arguments(&self) -> String {
        if self.parameters.is_empty() {
            return String::new();
        }
        format!(
            "[{}]",
            self.parameters
                .iter()
                .map(|parameter| parameter.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn encode_site_frame(site: &BoundaryFacadeSiteId) -> String {
    let mut encoded = format!("M{}_", site.module_segments().len());
    for segment in site.module_segments() {
        write_identity_component(&mut encoded, 'C', segment);
    }
    match site.owner() {
        BoundaryFacadeSiteOwner::HostFunction { name } => {
            encoded.push_str("H_");
            write_identity_component(&mut encoded, 'N', name);
        }
        BoundaryFacadeSiteOwner::ExportedFunction { name } => {
            encoded.push_str("E_");
            write_identity_component(&mut encoded, 'N', name);
        }
        BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => {
            encoded.push_str("C_");
            write_identity_component(&mut encoded, 'T', newtype);
            write_identity_component(&mut encoded, 'N', member);
        }
        BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
            encoded.push_str("P_");
            write_identity_component(&mut encoded, 'T', newtype);
            write_identity_component(&mut encoded, 'N', member);
        }
    }
    encoded
}

fn write_identity_component(target: &mut String, tag: char, component: &str) {
    let component = crate::backends::public_names::host_name_core(component);
    let escaped = escape_identity_component(&component);
    write!(target, "{tag}{}_{}", escaped.len(), escaped).expect("writing to String cannot fail");
}

fn escape_identity_component(component: &str) -> String {
    let mut escaped = String::new();
    for byte in component.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => escaped.push(char::from(byte)),
            b'_' => escaped.push_str("_u"),
            _ => write!(&mut escaped, "_x{byte:02x}").expect("writing to String cannot fail"),
        }
    }
    escaped
}

#[derive(Clone, Debug)]
enum GoNominalPlan<'a> {
    Host {
        arity: usize,
        binding: BoundaryHostTypeBinding,
        exact_boundary_type: Option<GoType>,
        role_adapter: Option<GoRoleAdapter>,
        parametric_carrier: Option<GoHostTypeCarrier>,
    },
    Carrier {
        arity: usize,
        carrier: GoNewtypeCarrier,
    },
    Transparent {
        arity: usize,
        existential_count: usize,
        payload: &'a BoundaryNewtypePayloadPlan,
    },
}

impl GoNominalPlan<'_> {
    fn arity(&self) -> usize {
        match self {
            Self::Host { arity, .. }
            | Self::Carrier { arity, .. }
            | Self::Transparent { arity, .. } => *arity,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct GoReachability {
    shells: BTreeSet<FacadeShellId>,
    pub(super) carriers: BTreeSet<GoNewtypeCarrier>,
    contextual_sums: BTreeMap<GoFacadeContext, GoPreparedSumRow>,
    indices: GoIndexDeclarations,
    carrier_parameters: BTreeSet<GoType>,
    recursion_probe: bool,
}

/// Owned dependencies of conversions emitted within a single module.
#[derive(Default)]
pub(crate) struct GoBodyRequirements(GoReachability);

impl GoBodyRequirements {
    pub(super) fn shape_claims(&self) -> impl Iterator<Item = PublicNameClaim> + '_ {
        self.0.shape_claims()
    }

    pub(crate) fn record(&mut self, site: &GoFacadeSite<'_>) -> Result<(), GoFacadeError> {
        let root = site.body_root()?.semantic.traversal;
        let mut reachable = GoReachability::default();
        site.index_type(&root, &mut reachable.indices)?;
        site.render_context(&root, &mut reachable)?;
        // Contextual rows belong to their individual site, not this module's
        // declaration dependency inventory.
        reachable.contextual_sums.clear();
        self.0.merge(reachable)
    }

    pub(crate) fn merge(&mut self, other: Self) -> Result<(), GoFacadeError> {
        self.0.merge(other.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct GoPreparedSumRow {
    concrete_type: GoType,
    indices: BTreeMap<GoType, GoIndexType>,
}

fn shape_claims<'a>(
    shells: impl Iterator<Item = &'a FacadeShellId> + 'a,
    indices: &'a GoIndexDeclarations,
) -> impl Iterator<Item = PublicNameClaim> + 'a {
    shells
        .flat_map(super::naming::value_claims)
        .chain(indices.shapes.iter().map(|id| ShapeRole::Index.claim(id)))
}

impl GoReachability {
    pub(super) fn shape_claims(&self) -> impl Iterator<Item = PublicNameClaim> + '_ {
        shape_claims(self.shells.iter(), &self.indices)
    }

    fn merge(&mut self, other: Self) -> Result<(), GoFacadeError> {
        self.shells.extend(other.shells);
        self.carriers.extend(other.carriers);
        self.indices.merge(other.indices)?;
        self.carrier_parameters.extend(other.carrier_parameters);
        for (context, concrete_type) in other.contextual_sums {
            if let Some(previous) = self.contextual_sums.insert(context, concrete_type.clone())
                && previous != concrete_type
            {
                return Err(GoFacadeError::new(
                    "one semantic sum context rendered two concrete Row types",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct GoContextualSumRow {
    ordinal: u64,
    name: GoIdentifier,
    concrete_type: GoType,
    type_arguments: String,
    type_declaration: String,
}

#[derive(Clone, Debug)]
enum GoRenderResult {
    Complete(GoRenderedType),
    Cycle(QualifiedTypeName),
}

#[derive(Clone, Debug)]
struct GoRenderedType {
    ty: GoType,
    erasure: Option<GoErasureReason>,
}

impl GoRenderedType {
    fn concrete(ty: impl Into<String>) -> Self {
        Self {
            ty: GoType::new(ty),
            erasure: None,
        }
    }

    fn erased(reason: GoErasureReason) -> Self {
        Self {
            ty: GoType::new(ERASED_TYPE),
            erasure: Some(reason),
        }
    }
}

enum GoResolvedHead {
    Nominal {
        name: QualifiedTypeName,
        arguments: Vec<GoFacadeTraversal>,
        caller: GoFacadeTraversal,
    },
    Erased(GoErasureReason, Vec<GoFacadeTraversal>),
}

/// One prepared callable plus its exact site-local nominal snapshot.
///
/// The borrowed prepared site keeps semantic and live execution topology
/// paired by construction. A retained site exposes no execution value.
pub(crate) struct GoFacadeSite<'a> {
    prepared: Option<PreparedBoundaryCallableSite<'a>>,
    #[cfg(feature = "cli")]
    epoch: Option<(
        &'a BoundaryFacadeSiteId,
        &'a crate::backends::boundary_facade::CheckedEpochCallablePresentation,
    )>,
    root: GoFacadeRoot<'a>,
    nominal_dependencies: &'a BoundaryNominalDependencies,
    index_names: Arc<BTreeMap<QualifiedTypeName, String>>,
    shape_names: ShapeNames,
    nominals: BTreeMap<QualifiedTypeName, GoNominalPlan<'a>>,
    contextual_sum_rows: BTreeMap<GoFacadeContext, GoContextualSumRow>,
    local_sum_rows: BTreeMap<GoFacadeContext, GoPreparedSumRow>,
    recursive_skins: BTreeMap<QualifiedTypeName, GoNewtypeCarrier>,
    stage_host_type: GoType,
    carrier_parameters: BTreeSet<GoType>,
}

/// The root semantic arena and the independently paired presentation and
/// live execution arenas. Retained sites have presentation but no execution.
struct GoFacadeRoot<'a> {
    semantic: &'a BoundaryFacadePlan,
    presentation: &'a BoundaryFacadeExecutionPlan,
    execution: Option<&'a BoundaryFacadeExecutionPlan>,
    body_payloads: Option<&'a BTreeMap<QualifiedTypeName, BoundaryFacadeExecutionPlan>>,
}

fn prepare_nominals<'a>(
    dependencies: &'a BoundaryNominalDependencies,
    root_bindings: &GoHostBindingPlan,
) -> Result<BTreeMap<QualifiedTypeName, GoNominalPlan<'a>>, GoFacadeError> {
    let mut nominals = BTreeMap::new();
    for (name, declaration) in dependencies.declarations() {
        let plan = match declaration {
            BoundaryNominalDeclaration::HostType {
                type_params,
                binding,
            } => GoNominalPlan::Host {
                arity: type_params.len(),
                binding: *binding,
                exact_boundary_type: root_bindings.exact_type(name).cloned(),
                role_adapter: root_bindings.role_adapter(name).cloned(),
                parametric_carrier: root_bindings.parametric_carrier(name).cloned(),
            },
            BoundaryNominalDeclaration::Newtype {
                type_params,
                existential_params,
                transparent_payload: Some(payload),
                surface: BoundaryNewtypeSurface::Both { .. },
            } => GoNominalPlan::Transparent {
                arity: type_params.len(),
                existential_count: existential_params.len(),
                payload,
            },
            BoundaryNominalDeclaration::Newtype {
                type_params,
                transparent_payload: None,
                surface,
                ..
            } if surface.uses_nominal_carrier() => GoNominalPlan::Carrier {
                arity: type_params.len(),
                carrier: GoNewtypeCarrier::with_parameters(
                    name,
                    type_params,
                    root_bindings.nominal_names.get(name).map(String::as_str),
                )?,
            },
            BoundaryNominalDeclaration::Newtype { .. } => {
                return Err(GoFacadeError::new(format!(
                    "prepared nominal {}.{} has inconsistent newtype surface/payload facts",
                    name.module_segments().join("."),
                    name.name()
                )));
            }
        };
        if nominals.insert(name.clone(), plan).is_some() {
            return Err(GoFacadeError::new(
                "one site-local nominal declaration occurred more than once",
            ));
        }
    }
    Ok(nominals)
}

impl<'a> GoFacadeSite<'a> {
    fn prepare(
        prepared: PreparedBoundaryCallableSite<'a>,
        root_bindings: &GoHostBindingPlan,
    ) -> Result<Self, GoFacadeError> {
        let nominals = prepare_nominals(prepared.nominals(), root_bindings)?;
        let root = GoFacadeRoot {
            semantic: prepared.plan().facade(),
            presentation: prepared.presentation().root_uses(),
            execution: prepared.execution().map(|execution| execution.root_uses()),
            body_payloads: None,
        };
        let mut site = Self {
            prepared: Some(prepared),
            #[cfg(feature = "cli")]
            epoch: None,
            root,
            nominal_dependencies: prepared.nominals(),
            index_names: Arc::clone(&root_bindings.index_names),
            shape_names: root_bindings.shape_names.clone(),
            nominals,
            contextual_sum_rows: BTreeMap::new(),
            local_sum_rows: BTreeMap::new(),
            recursive_skins: BTreeMap::new(),
            carrier_parameters: BTreeSet::new(),
            stage_host_type: GoType::new(format!(
                "func({})",
                root_bindings
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
        site.prepare_recursive_skins(&root_bindings.nominal_names)?;
        Ok(site)
    }

    fn prepare_body(
        root_bindings: &GoHostBindingPlan,
        body: &'a PreparedBodyFacade,
    ) -> Result<Self, GoFacadeError> {
        let mut site = Self::prepare_value(
            root_bindings,
            &body.semantic,
            &body.execution,
            &body.nominals,
            &body.transparent_payloads,
            true,
        )?;
        let root = site.root_facade().root_use()?.traversal;
        let mut reachable = GoReachability::default();
        site.render_context(&root, &mut reachable)?;
        site.local_sum_rows = reachable.contextual_sums;
        Ok(site)
    }

    fn prepare_value(
        root_bindings: &GoHostBindingPlan,
        semantic: &'a BoundaryFacadePlan,
        presentation: &'a BoundaryFacadeExecutionPlan,
        nominals: &'a BoundaryNominalDependencies,
        payloads: &'a BTreeMap<QualifiedTypeName, BoundaryFacadeExecutionPlan>,
        live: bool,
    ) -> Result<Self, GoFacadeError> {
        let mut site = Self {
            prepared: None,
            #[cfg(feature = "cli")]
            epoch: None,
            root: GoFacadeRoot {
                semantic,
                presentation,
                execution: live.then_some(presentation),
                body_payloads: Some(payloads),
            },
            nominal_dependencies: nominals,
            index_names: Arc::clone(&root_bindings.index_names),
            shape_names: root_bindings.shape_names.clone(),
            nominals: prepare_nominals(nominals, root_bindings)?,
            contextual_sum_rows: BTreeMap::new(),
            local_sum_rows: BTreeMap::new(),
            recursive_skins: BTreeMap::new(),
            carrier_parameters: BTreeSet::new(),
            stage_host_type: GoType::new(format!(
                "func({})",
                root_bindings
                    .parameters
                    .iter()
                    .map(|parameter| parameter.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        };
        site.prepare_recursive_skins(&root_bindings.nominal_names)?;
        Ok(site)
    }

    pub(crate) fn alias_root(
        &self,
        binders: impl IntoIterator<Item = FacadeBinderId>,
    ) -> Result<GoFacadeUseRef<'_, 'a>, GoFacadeError> {
        self.alias_root_with_selection(binders, true)
    }

    pub(crate) fn alias_binder(&self, binder: FacadeBinderId, index: usize) -> (String, String) {
        let kind = &self.root.semantic.binder(binder).kind;
        if self.native_type_parameter(index, kind) {
            (format!("KioT{index}"), "any".to_owned())
        } else {
            (
                format!("KioI{index}"),
                format!("KioIndexKind_{}", index::kind_key(kind)),
            )
        }
    }

    fn alias_root_with_selection(
        &self,
        binders: impl IntoIterator<Item = FacadeBinderId>,
        native: bool,
    ) -> Result<GoFacadeUseRef<'_, 'a>, GoFacadeError> {
        let arguments = binders.into_iter().enumerate().map(|(index, binder)| {
            let kind = &self.root.semantic.binder(binder).kind;
            let term = if native && self.native_type_parameter(index, kind) {
                GoFacadeTerm::Native(GoType::new(format!("KioT{index}")))
            } else {
                GoFacadeTerm::Index(GoIndexType {
                    ty: GoType::new(format!("KioI{index}")),
                    kind: kind.clone(),
                })
            };
            (binder, term)
        });
        self.alias_root_with_terms(arguments)
    }

    fn alias_root_with_terms(
        &self,
        terms: impl IntoIterator<Item = (FacadeBinderId, GoFacadeTerm)>,
    ) -> Result<GoFacadeUseRef<'_, 'a>, GoFacadeError> {
        let mut arena = self.root_facade();
        let mut substitutions = BTreeMap::new();
        for (index, (binder, term)) in terms.into_iter().enumerate() {
            let context = GoFacadeContext {
                term: Arc::new(term),
                typed_stages: false,
                next_index: 0,
            };
            substitutions.insert(binder, context.clone());
            Arc::make_mut(&mut arena.bound_args).insert(
                binder,
                GoFacadeTraversal {
                    context,
                    bound_args: Arc::new(BTreeMap::new()),
                    active_newtypes: Arc::clone(&arena.active_newtypes),
                },
            );
            arena.next_index = index + 1;
        }
        arena.substitutions = Arc::new(substitutions);
        arena.root_use()
    }

    #[cfg(feature = "cli")]
    pub(super) fn prepare_checked_epoch(
        id: &'a BoundaryFacadeSiteId,
        checked: &'a crate::backends::boundary_facade::CheckedEpochCallablePresentation,
        selected: bool,
    ) -> Result<(Self, GoReachability, GoHostBindingPlan), GoFacadeError> {
        let mut bindings = GoHostBindingPlan::default();
        bindings.add_checked_declarations(&checked.nominals)?;
        let mut site = Self::prepare_value(
            &bindings,
            checked.plan.facade(),
            checked.presentation.root_uses(),
            &checked.nominals,
            checked.presentation.transparent_payloads(),
            false,
        )?;
        site.epoch = Some((id, checked));
        let mut reachable = GoReachability::default();
        let entry = site.callable_entry_with_indices(selected)?;
        site.collect_entry_reachability(&entry, &mut reachable)?;
        site.local_sum_rows = std::mem::take(&mut reachable.contextual_sums);
        Ok((site, reachable, bindings))
    }

    pub(crate) fn body_root(&self) -> Result<GoLiveFacadeUseRef<'_, 'a>, GoFacadeError> {
        if self.root.body_payloads.is_none() {
            return Err(GoFacadeError::new("body root requires a body-local facade"));
        }
        Ok(GoLiveFacadeUseRef::new(
            GoLiveUseContext { site: self },
            self.root_facade().root_use()?,
        ))
    }

    fn prepare_recursive_skins(
        &mut self,
        nominal_names: &BTreeMap<QualifiedTypeName, String>,
    ) -> Result<(), GoFacadeError> {
        let mut recursive_skins = BTreeMap::new();
        for (name, nominal) in &self.nominals {
            let GoNominalPlan::Transparent { arity, .. } = nominal else {
                continue;
            };
            let caller =
                GoFacadeTraversal::erased(GoErasureReason::UnboundType, Arc::new(Vec::new()));
            let arguments = vec![caller.clone(); *arity];
            let mut probe = GoReachability {
                recursion_probe: true,
                ..GoReachability::default()
            };
            if let GoRenderResult::Complete(GoRenderedType {
                erasure: Some(GoErasureReason::RecursiveBoth(target)),
                ..
            }) = self.render_nominal(name, &arguments, &caller, &mut probe)?
                && &target == name
            {
                let Some(BoundaryNominalDeclaration::Newtype { type_params, .. }) =
                    self.nominal_dependencies.declaration(name)
                else {
                    unreachable!("transparent nominal owns a newtype declaration")
                };
                let mut carrier = GoNewtypeCarrier::with_parameters(
                    name,
                    type_params,
                    nominal_names.get(name).map(String::as_str),
                )?;
                carrier.transparent_body = true;
                recursive_skins.insert(name.clone(), carrier);
            }
        }
        self.recursive_skins = recursive_skins;
        Ok(())
    }

    pub(crate) fn id(&self) -> &BoundaryFacadeSiteId {
        #[cfg(feature = "cli")]
        if let Some((id, _)) = self.epoch {
            return id;
        }
        self.prepared().site()
    }

    pub(crate) fn prepared(&self) -> PreparedBoundaryCallableSite<'a> {
        self.prepared
            .expect("only callable facade roots have callable authority")
    }

    pub(crate) fn removed_at_version(&self) -> Option<u32> {
        self.prepared
            .and_then(|prepared| prepared.retained())
            .map(|metadata| metadata.removed_at_version())
    }

    fn provenance(&self) -> GoDeclarationProvenance {
        self.removed_at_version()
            .map_or(GoDeclarationProvenance::Live, |removed_at_version| {
                GoDeclarationProvenance::Retained { removed_at_version }
            })
    }

    fn callable(&self) -> &'a BoundaryCallablePlan {
        #[cfg(feature = "cli")]
        if let Some((_, checked)) = self.epoch {
            return &checked.plan;
        }
        self.prepared().plan()
    }

    fn presentation(&self) -> &'a crate::backends::boundary_facade::CallablePresentationLayout {
        #[cfg(feature = "cli")]
        if let Some((_, checked)) = self.epoch {
            return &checked.presentation;
        }
        self.prepared().presentation()
    }

    pub(crate) fn retained_presentation(&self) -> bool {
        matches!(
            self.presentation().represented(),
            Some(crate::backends::boundary_facade::RepresentedBoundarySite::Retained { .. })
        )
    }

    fn execution(&self) -> Option<&'a CallableExecutionLayout> {
        self.prepared.and_then(|prepared| prepared.execution())
    }

    pub(crate) fn live(&self) -> Option<GoLiveFacadeSite<'_, 'a>> {
        if self.root.body_payloads.is_some() {
            return None;
        }
        Some(GoLiveFacadeSite {
            site: self,
            execution: self.execution()?,
        })
    }

    fn root_facade(&self) -> GoFacadeArenaRef<'_, 'a> {
        GoFacadeArenaRef {
            site: self,
            arena: GoFacadeArenaId::Root,
            substitutions: Arc::new(BTreeMap::new()),
            bound_args: Arc::new(BTreeMap::new()),
            active_newtypes: Arc::new(Vec::new()),
            typed_stages: true,
            next_index: 0,
        }
    }

    /// Exact semantic root used for stable live and retained FFI aliases.
    /// Runtime actions require the separate [`GoLiveFacadeSite`] capability.
    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn semantic_root(&self) -> Result<GoFacadeUseRef<'_, 'a>, GoFacadeError> {
        self.root_facade().root_use()
    }

    /// Semantic declaration cut used for stable live and retained aliases.
    ///
    /// The projection contextualizes every value slot and the post-cut return
    /// under the type binders consumed by earlier heads and pairs them with
    /// source-parameter presentation. It carries no live cursor or execution
    /// authority; those remain exclusive to [`GoLiveFacadeSite::callable_entry`].
    pub(crate) fn callable_entry(&self) -> Result<GoCallableEntry<'_, 'a>, GoFacadeError> {
        self.callable_entry_with_indices(false)
    }

    pub(crate) fn callable_entry_with_indices(
        &self,
        selected: bool,
    ) -> Result<GoCallableEntry<'_, 'a>, GoFacadeError> {
        self.callable_entry_with_selection(selected, false)
    }

    pub(crate) fn alias_entry(
        &self,
        selected: bool,
        native: bool,
    ) -> Result<(Vec<GoPublicParameter<'_, 'a>>, GoFacadeUseRef<'_, 'a>), GoFacadeError> {
        let entry = self.callable_entry_with_selection(selected, native)?;
        let mut parameters = Vec::new();
        for stage in entry
            .stages()
            .iter()
            .filter_map(GoCallableHeadStage::value_stage)
        {
            parameters.extend(stage.public_parameters()?);
        }
        let mut result = entry.returned().clone();
        if self.is_existential_projector() {
            let GoFacadeUseView::Forall(selection) = result.view()? else {
                unreachable!("a checked existential projector selects its result");
            };
            let GoFacadeUseView::Function(continuation) = selection.result().view()? else {
                unreachable!("a checked existential projector accepts its continuation");
            };
            let [parameter] = continuation.slots() else {
                unreachable!("a checked existential projector has one continuation parameter");
            };
            parameters.push(GoPublicParameter::Value(parameter.clone()));
            result = continuation.result().clone();
        }
        Ok((parameters, result))
    }

    pub(crate) fn is_existential_projector(&self) -> bool {
        let BoundaryFacadeSiteOwner::NewtypeProjector { newtype, .. } = self.id().owner() else {
            return false;
        };
        let name = QualifiedTypeName::new(self.id().module_segments().to_vec(), newtype)
            .expect("go projector has a qualified nominal");
        matches!(self.nominal_dependencies.declaration(&name),
            Some(BoundaryNominalDeclaration::Newtype { existential_params, .. })
                if !existential_params.is_empty())
    }

    pub(crate) fn native_type_parameter(&self, index: usize, kind: &crate::ast::Kind) -> bool {
        *kind == crate::ast::Kind::Star
            && !self
                .carrier_parameters
                .contains(&GoType::new(format!("KioI{index}")))
    }

    fn callable_entry_with_selection(
        &self,
        selected: bool,
        native: bool,
    ) -> Result<GoCallableEntry<'_, 'a>, GoFacadeError> {
        let semantic = self.callable().entry();
        let mut current = self.root_facade().root_use()?.traversal;
        let mut stages = Vec::with_capacity(semantic.head_stages.len());
        let mut index_count = 0;

        for (semantic_stage, presentation) in semantic
            .head_stages
            .into_iter()
            .zip(self.presentation().head_stages())
        {
            match semantic_stage {
                BoundaryCallableHeadStage::Type { id, binder } => {
                    let FacadeUse::Forall {
                        binder: actual,
                        result,
                        ..
                    } = self.use_at(&current.context)?
                    else {
                        return Err(GoFacadeError::new(
                            "semantic type head does not point at a Forall use",
                        ));
                    };
                    if actual != &id {
                        return Err(GoFacadeError::new(
                            "semantic type head binder differs from its facade use",
                        ));
                    }
                    stages.push(GoCallableHeadStage::Type(GoCallableTypeHeadStage {
                        id,
                        binder,
                    }));

                    let GoFacadeTerm::Use {
                        source,
                        substitutions,
                    } = current.context.term.as_ref()
                    else {
                        unreachable!("a semantic Forall head has a semantic source")
                    };
                    let argument = if selected
                        && native
                        && self.native_type_parameter(index_count, &binder.kind)
                    {
                        GoFacadeTraversal {
                            context: GoFacadeContext {
                                term: Arc::new(GoFacadeTerm::Native(GoType::new(format!(
                                    "KioT{index_count}"
                                )))),
                                typed_stages: false,
                                next_index: 0,
                            },
                            bound_args: Arc::new(BTreeMap::new()),
                            active_newtypes: Arc::clone(&current.active_newtypes),
                        }
                    } else if selected {
                        GoFacadeTraversal {
                            context: GoFacadeContext {
                                term: Arc::new(GoFacadeTerm::Index(GoIndexType {
                                    ty: GoType::new(format!("KioI{index_count}")),
                                    kind: binder.kind.clone(),
                                })),
                                typed_stages: true,
                                next_index: 0,
                            },
                            bound_args: Arc::new(BTreeMap::new()),
                            active_newtypes: Arc::clone(&current.active_newtypes),
                        }
                    } else {
                        GoFacadeTraversal::erased(
                            GoErasureReason::UnboundType,
                            Arc::clone(&current.active_newtypes),
                        )
                    };
                    index_count += 1;
                    let mut nested = substitutions.as_ref().clone();
                    nested.insert(id, argument.context.clone());
                    let mut bound_args = current.bound_args.as_ref().clone();
                    bound_args.insert(id, argument);
                    current = GoFacadeTraversal {
                        context: GoFacadeContext::use_in(
                            source.arena.clone(),
                            *result,
                            Arc::new(nested),
                            current.context.typed_stages,
                            index_count,
                        ),
                        bound_args: Arc::new(bound_args),
                        active_newtypes: Arc::clone(&current.active_newtypes),
                    };
                }
                BoundaryCallableHeadStage::Value { slots } => {
                    let CallableExecutionStage::Value(layout) = presentation else {
                        unreachable!("a prepared callable pairs semantic and presentation heads")
                    };
                    let FacadeUse::Function {
                        slots: actual,
                        result,
                        ..
                    } = self.use_at(&current.context)?
                    else {
                        return Err(GoFacadeError::new(
                            "semantic value head does not point at a Function use",
                        ));
                    };
                    if actual.as_slice() != slots {
                        return Err(GoFacadeError::new(
                            "semantic value head slots differ from their facade use",
                        ));
                    }
                    let slots = slots
                        .iter()
                        .map(|slot| {
                            Ok(GoFacadeUseRef {
                                site: self,
                                traversal: self.child_traversal(&current, *slot)?,
                            })
                        })
                        .collect::<Result<Vec<_>, GoFacadeError>>()?;
                    stages.push(GoCallableHeadStage::Value(GoCallableValueHeadStage {
                        slots,
                        layout,
                    }));
                    current = self.child_traversal(&current, *result)?;
                }
            }
        }

        let Some(source) = Self::source_of(&current.context) else {
            return Err(GoFacadeError::new(
                "semantic callable returned cursor has no semantic source",
            ));
        };
        if source.use_id() != semantic.returned {
            return Err(GoFacadeError::new(
                "semantic callable traversal did not stop at its declared returned use",
            ));
        }
        Ok(GoCallableEntry {
            stages,
            returned: GoFacadeUseRef {
                site: self,
                traversal: current,
            },
        })
    }

    fn execution_use(&self, source: &GoFacadeUseSource) -> Option<&'a BoundaryFacadeExecutionUse> {
        Some(match &source.arena {
            GoFacadeArenaId::Root => self.root.execution?.use_at(source.use_id),
            GoFacadeArenaId::TransparentPayload(name) => match self.root.body_payloads {
                Some(payloads) => payloads.get(name)?.use_at(source.use_id),
                None => self
                    .execution()?
                    .transparent_payload(name)?
                    .use_at(source.use_id),
            },
        })
    }

    fn presentation_use(&self, source: &GoFacadeUseSource) -> &'a BoundaryFacadeExecutionUse {
        match &source.arena {
            GoFacadeArenaId::Root => self.root.presentation.use_at(source.use_id),
            GoFacadeArenaId::TransparentPayload(name) => match self.root.body_payloads {
                Some(payloads) => payloads.get(name),
                None => self.prepared().presentation().transparent_payload(name),
            }
            .expect("a prepared transparent payload has presentation metadata")
            .use_at(source.use_id),
        }
    }

    fn arena_plan(&self, arena: &GoFacadeArenaId) -> Result<&BoundaryFacadePlan, GoFacadeError> {
        match arena {
            GoFacadeArenaId::Root => Ok(self.root.semantic),
            GoFacadeArenaId::TransparentPayload(name) => match self.nominals.get(name) {
                Some(GoNominalPlan::Transparent { payload, .. }) => Ok(payload.facade()),
                _ => Err(GoFacadeError::new(
                    "facade cursor names a missing transparent payload arena",
                )),
            },
        }
    }

    fn payload_plan(
        &self,
        name: &QualifiedTypeName,
    ) -> Result<(&GoNominalPlan<'a>, &'a BoundaryNewtypePayloadPlan), GoFacadeError> {
        let nominal = self.nominals.get(name).ok_or_else(|| {
            GoFacadeError::new(format!(
                "facade site is missing nominal {}.{}",
                name.module_segments().join("."),
                name.name()
            ))
        })?;
        match nominal {
            GoNominalPlan::Transparent { payload, .. } => Ok((nominal, payload)),
            _ => Err(GoFacadeError::new(
                "requested nominal does not have a transparent payload",
            )),
        }
    }

    fn instantiate_payload_arena(
        &self,
        name: &QualifiedTypeName,
        arguments: &[GoFacadeContext],
    ) -> Result<GoFacadeArenaRef<'_, 'a>, GoFacadeError> {
        let (nominal, payload) = self.payload_plan(name)?;
        let GoNominalPlan::Transparent {
            arity,
            existential_count,
            ..
        } = nominal
        else {
            unreachable!("payload_plan returns only transparent nominals")
        };
        if arguments.len() != *arity {
            return Err(GoFacadeError::new(format!(
                "transparent nominal {}.{} expected {} arguments, got {}",
                name.module_segments().join("."),
                name.name(),
                arity,
                arguments.len()
            )));
        }
        let declaration_binders = payload.declaration_binders();
        if declaration_binders.len() != arity + existential_count {
            return Err(GoFacadeError::new(
                "transparent payload binder inventory disagrees with its nominal declaration",
            ));
        }
        let mut substitutions = BTreeMap::new();
        for (binder, argument) in declaration_binders.iter().take(*arity).zip(arguments) {
            substitutions.insert(*binder, argument.clone());
        }
        for binder in declaration_binders.iter().skip(*arity) {
            substitutions.insert(
                *binder,
                GoFacadeContext::erased(GoErasureReason::Existential),
            );
        }
        Ok(GoFacadeArenaRef {
            site: self,
            arena: GoFacadeArenaId::TransparentPayload(name.clone()),
            substitutions: Arc::new(substitutions),
            bound_args: Arc::new(BTreeMap::new()),
            active_newtypes: Arc::new(Vec::new()),
            typed_stages: true,
            next_index: 0,
        })
    }

    fn instantiate_payload_traversal(
        &self,
        name: &QualifiedTypeName,
        arguments: &[GoFacadeTraversal],
        caller: &GoFacadeTraversal,
    ) -> Result<GoFacadeTraversal, GoFacadeError> {
        let argument_contexts = arguments
            .iter()
            .map(|argument| argument.context.clone())
            .collect::<Vec<_>>();
        let mut arena = self.instantiate_payload_arena(name, &argument_contexts)?;
        arena.typed_stages = caller.context.typed_stages;
        arena.next_index = caller.context.next_index;
        let payload = arena.root_use()?;
        let (nominal, payload_plan) = self.payload_plan(name)?;
        let GoNominalPlan::Transparent {
            arity,
            existential_count,
            ..
        } = nominal
        else {
            unreachable!("payload_plan returns only transparent nominals")
        };
        let mut bound_args = BTreeMap::new();
        for (binder, argument) in payload_plan
            .declaration_binders()
            .iter()
            .take(*arity)
            .zip(arguments)
        {
            bound_args.insert(*binder, argument.clone());
        }
        for binder in payload_plan
            .declaration_binders()
            .iter()
            .skip(*arity)
            .take(*existential_count)
        {
            bound_args.insert(
                *binder,
                GoFacadeTraversal::erased(
                    GoErasureReason::Existential,
                    Arc::clone(&caller.active_newtypes),
                ),
            );
        }
        let mut active_newtypes = caller.active_newtypes.as_ref().clone();
        active_newtypes.push(name.clone());
        Ok(GoFacadeTraversal {
            context: payload.traversal.context,
            bound_args: Arc::new(bound_args),
            active_newtypes: Arc::new(active_newtypes),
        })
    }

    fn use_at(&self, context: &GoFacadeContext) -> Result<&FacadeUse, GoFacadeError> {
        let GoFacadeTerm::Use { source, .. } = context.term.as_ref() else {
            return Err(GoFacadeError::new(
                "an erased facade term has no source use",
            ));
        };
        let plan = self.arena_plan(&source.arena)?;
        plan.uses()
            .get(source.use_id.index())
            .ok_or_else(|| GoFacadeError::new("facade cursor use ID is outside its source arena"))
    }

    fn child_context(
        &self,
        parent: &GoFacadeContext,
        use_id: FacadeUseId,
    ) -> Result<GoFacadeContext, GoFacadeError> {
        let GoFacadeTerm::Use {
            source,
            substitutions,
        } = parent.term.as_ref()
        else {
            return Err(GoFacadeError::new("an erased facade term has no child use"));
        };
        let plan = self.arena_plan(&source.arena)?;
        if plan.uses().get(use_id.index()).is_none() {
            return Err(GoFacadeError::new(
                "facade child use ID is outside its source arena",
            ));
        }
        Ok(GoFacadeContext::use_in(
            source.arena.clone(),
            use_id,
            Arc::clone(substitutions),
            parent.typed_stages,
            parent.next_index,
        ))
    }

    fn child_traversal(
        &self,
        parent: &GoFacadeTraversal,
        use_id: FacadeUseId,
    ) -> Result<GoFacadeTraversal, GoFacadeError> {
        Ok(GoFacadeTraversal {
            context: self.child_context(&parent.context, use_id)?,
            bound_args: Arc::clone(&parent.bound_args),
            active_newtypes: Arc::clone(&parent.active_newtypes),
        })
    }

    fn resolve_bound_traversal(
        &self,
        traversal: &GoFacadeTraversal,
        binder: FacadeBinderId,
    ) -> Result<GoFacadeTraversal, GoFacadeError> {
        if let Some(argument) = traversal.bound_args.get(&binder) {
            return Ok(argument.clone());
        }
        let GoFacadeTerm::Use { substitutions, .. } = traversal.context.term.as_ref() else {
            return Err(GoFacadeError::new("an erased facade term has no binder"));
        };
        if substitutions.contains_key(&binder) {
            return Err(GoFacadeError::new(
                "a substituted facade binder is missing traversal provenance",
            ));
        }
        Ok(GoFacadeTraversal::erased(
            GoErasureReason::UnboundType,
            Arc::clone(&traversal.active_newtypes),
        ))
    }

    fn render_context(
        &self,
        traversal: &GoFacadeTraversal,
        reachability: &mut GoReachability,
    ) -> Result<GoRenderResult, GoFacadeError> {
        let context = &traversal.context;
        match context.term.as_ref() {
            GoFacadeTerm::Use { .. } => {}
            GoFacadeTerm::Native(ty) => {
                return Ok(GoRenderResult::Complete(GoRenderedType::concrete(
                    ty.as_str(),
                )));
            }
            GoFacadeTerm::Index(index) => {
                reachability.indices.kind(&index.kind)?;
                return Ok(GoRenderResult::Complete(GoRenderedType::concrete(format!(
                    "Prepared[{}]",
                    index.ty
                ))));
            }
            GoFacadeTerm::Erased(reason) => {
                return Ok(GoRenderResult::Complete(GoRenderedType::erased(
                    reason.clone(),
                )));
            }
        }
        match self.use_at(context)? {
            FacadeUse::Unit { .. } => Ok(GoRenderResult::Complete(GoRenderedType::concrete(
                UNIT_TYPE,
            ))),
            FacadeUse::Bottom { .. } => Ok(GoRenderResult::Complete(GoRenderedType::erased(
                GoErasureReason::Bottom,
            ))),
            FacadeUse::Bound { binder, .. } => {
                let substituted = self.resolve_bound_traversal(traversal, *binder)?;
                self.render_context(&substituted, reachability)
            }
            FacadeUse::Nominal { name, .. } => {
                self.render_nominal(name, &[], traversal, reachability)
            }
            FacadeUse::Apply { .. } => {
                let head = self.resolve_application_head(traversal, Vec::new())?;
                match head {
                    GoResolvedHead::Nominal {
                        name,
                        arguments,
                        caller,
                    } => self.render_nominal(&name, &arguments, &caller, reachability),
                    GoResolvedHead::Erased(reason, arguments) => {
                        if reachability.recursion_probe {
                            for argument in arguments {
                                if let GoRenderResult::Cycle(target) =
                                    self.render_context(&argument, reachability)?
                                {
                                    return Ok(GoRenderResult::Cycle(target));
                                }
                            }
                        }
                        if let Some(index) =
                            self.index_type(traversal, &mut reachability.indices)?
                        {
                            return Ok(GoRenderResult::Complete(GoRenderedType::concrete(
                                format!("Prepared[{}]", index.ty),
                            )));
                        }
                        Ok(GoRenderResult::Complete(GoRenderedType::erased(reason)))
                    }
                }
            }
            FacadeUse::Product { shell, args, .. } => {
                reachability.shells.insert(shell.clone());
                let mut rendered = Vec::with_capacity(args.len());
                for argument in args {
                    let child = self.child_traversal(traversal, *argument)?;
                    match self.render_context(&child, reachability)? {
                        GoRenderResult::Complete(complete) => rendered.push(complete.ty),
                        GoRenderResult::Cycle(target) => {
                            return Ok(GoRenderResult::Cycle(target));
                        }
                    }
                }
                let shell = GoFacadeShell::named(shell, &self.shape_names)?;
                Ok(GoRenderResult::Complete(GoRenderedType {
                    ty: shell.application(&rendered)?,
                    erasure: None,
                }))
            }
            FacadeUse::Sum { shell, args, .. } => {
                reachability.shells.insert(shell.clone());
                let mut rendered = Vec::with_capacity(args.len());
                for argument in args {
                    let child = self.child_traversal(traversal, *argument)?;
                    match self.render_context(&child, reachability)? {
                        GoRenderResult::Complete(complete) => rendered.push(complete.ty),
                        GoRenderResult::Cycle(target) => {
                            return Ok(GoRenderResult::Cycle(target));
                        }
                    }
                }
                let shell = GoFacadeShell::named(shell, &self.shape_names)?;
                let concrete_row = shell.concrete_row_type(&rendered)?;
                let mut indices = GoIndexDeclarations::default();
                self.index_type(traversal, &mut indices)?;
                let prepared_row = GoPreparedSumRow {
                    concrete_type: concrete_row,
                    indices: indices.parameters,
                };
                if let Some(previous) = reachability
                    .contextual_sums
                    .insert(context.clone(), prepared_row.clone())
                    && previous != prepared_row
                {
                    return Err(GoFacadeError::new(
                        "one semantic sum context rendered two concrete Row types",
                    ));
                }
                Ok(GoRenderResult::Complete(GoRenderedType {
                    ty: shell.application(&rendered)?,
                    erasure: None,
                }))
            }
            FacadeUse::Function { slots, result, .. } => {
                let mut params = Vec::with_capacity(slots.len());
                for slot in slots {
                    let child = self.child_traversal(traversal, *slot)?;
                    match self.render_context(&child, reachability)? {
                        GoRenderResult::Complete(complete) => params.push(complete.ty),
                        GoRenderResult::Cycle(target) => {
                            return Ok(GoRenderResult::Cycle(target));
                        }
                    }
                }
                let source =
                    Self::source_of(context).expect("a semantic function has its exact source use");
                let BoundaryFacadeExecutionUse::Function(layout) = self.presentation_use(&source)
                else {
                    unreachable!("a prepared function has its source-parameter presentation")
                };
                let mut grouped = Vec::with_capacity(layout.source_param_count());
                for parameter in layout.source_params() {
                    let values = &params[parameter.facade_slots()];
                    match parameter.adapter() {
                        CallableSourceParamAdapter::UnitValue => {}
                        CallableSourceParamAdapter::Identity => grouped.push(values[0].clone()),
                        CallableSourceParamAdapter::RightNest => {
                            let shell = parameter
                                .product_shell()
                                .expect("a grouped product parameter has its exact shell");
                            reachability.shells.insert(shell.clone());
                            let shell = GoFacadeShell::named(shell, &self.shape_names)?;
                            let indices = slots[parameter.facade_slots()]
                                .iter()
                                .map(|slot| {
                                    let child = self.child_traversal(traversal, *slot)?;
                                    self.index_type(&child, &mut reachability.indices)
                                        .map(|index| index.map(|index| index.ty))
                                })
                                .collect::<Result<Option<Vec<_>>, GoFacadeError>>()?;
                            if let Some(indices) = indices {
                                reachability.indices.product(
                                    &shell,
                                    &indices,
                                    self.provenance(),
                                )?;
                            }
                            grouped.push(shell.application(values)?);
                        }
                    }
                }
                let result = self.child_traversal(traversal, *result)?;
                let result = match self.render_context(&result, reachability)? {
                    GoRenderResult::Complete(complete) => complete.ty,
                    GoRenderResult::Cycle(target) => return Ok(GoRenderResult::Cycle(target)),
                };
                Ok(GoRenderResult::Complete(GoRenderedType::concrete(format!(
                    "func({}) {result}",
                    grouped
                        .iter()
                        .map(GoType::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ))))
            }
            FacadeUse::Forall { binder, result, .. } => {
                let nested = self.forall_result(traversal, *binder, *result, None)?;
                let index = if context.typed_stages {
                    self.index_type(traversal, &mut reachability.indices)?
                } else {
                    None
                };
                if index.is_some() {
                    let parameter = self.forall_parameter(traversal, *binder)?;
                    let selected =
                        self.forall_result(traversal, *binder, *result, Some(parameter))?;
                    self.index_type(&selected, &mut reachability.indices)?;
                    self.render_context(&selected, reachability)?;
                }
                Ok(match self.render_context(&nested, reachability)? {
                    GoRenderResult::Complete(result) => {
                        GoRenderResult::Complete(GoRenderedType::concrete(match index {
                            Some(index) => format!(
                                "TypeStage[{}, {}, {}]",
                                index.ty, result.ty, self.stage_host_type
                            ),
                            None => format!("func() {}", result.ty),
                        }))
                    }
                    GoRenderResult::Cycle(target) => GoRenderResult::Cycle(target),
                })
            }
        }
    }

    fn forall_parameter(
        &self,
        traversal: &GoFacadeTraversal,
        binder: FacadeBinderId,
    ) -> Result<GoIndexType, GoFacadeError> {
        let source = Self::source_of(&traversal.context).expect("a Forall has its semantic source");
        Ok(GoIndexType {
            ty: GoType::new(format!("KioI{}", traversal.context.next_index)),
            kind: self.arena_plan(&source.arena)?.binder(binder).kind.clone(),
        })
    }

    fn forall_result(
        &self,
        traversal: &GoFacadeTraversal,
        binder: FacadeBinderId,
        result: FacadeUseId,
        index: Option<GoIndexType>,
    ) -> Result<GoFacadeTraversal, GoFacadeError> {
        let GoFacadeTerm::Use {
            source,
            substitutions,
        } = traversal.context.term.as_ref()
        else {
            return Err(GoFacadeError::new("a Forall requires its semantic source"));
        };
        let typed_stages = index.is_some();
        let argument = match index {
            Some(index) => GoFacadeTraversal {
                context: GoFacadeContext {
                    term: Arc::new(GoFacadeTerm::Index(index)),
                    typed_stages: true,
                    next_index: 0,
                },
                bound_args: Arc::new(BTreeMap::new()),
                active_newtypes: Arc::clone(&traversal.active_newtypes),
            },
            None => GoFacadeTraversal::erased(
                GoErasureReason::UnboundType,
                Arc::clone(&traversal.active_newtypes),
            ),
        };
        let mut nested = substitutions.as_ref().clone();
        nested.insert(binder, argument.context.clone());
        let mut bound_args = traversal.bound_args.as_ref().clone();
        bound_args.insert(binder, argument);
        Ok(GoFacadeTraversal {
            context: GoFacadeContext::use_in(
                source.arena.clone(),
                result,
                Arc::new(nested),
                typed_stages,
                traversal.context.next_index + usize::from(typed_stages),
            ),
            bound_args: Arc::new(bound_args),
            active_newtypes: Arc::clone(&traversal.active_newtypes),
        })
    }

    fn render_nominal(
        &self,
        name: &QualifiedTypeName,
        arguments: &[GoFacadeTraversal],
        caller: &GoFacadeTraversal,
        reachability: &mut GoReachability,
    ) -> Result<GoRenderResult, GoFacadeError> {
        let nominal = self.nominals.get(name).ok_or_else(|| {
            GoFacadeError::new(format!(
                "facade site is missing nominal {}.{}",
                name.module_segments().join("."),
                name.name()
            ))
        })?;
        if arguments.len() != nominal.arity() {
            return Err(GoFacadeError::new(format!(
                "nominal {}.{} expected {} arguments, got {}",
                name.module_segments().join("."),
                name.name(),
                nominal.arity(),
                arguments.len()
            )));
        }
        if !reachability.recursion_probe
            && let Some(carrier) = self.recursive_skins.get(name)
        {
            return self.render_carrier(name, carrier, arguments, reachability);
        }
        match nominal {
            GoNominalPlan::Host {
                exact_boundary_type: Some(boundary_type),
                ..
            } => Ok(GoRenderResult::Complete(GoRenderedType::concrete(
                boundary_type.as_str(),
            ))),
            GoNominalPlan::Host {
                parametric_carrier: Some(carrier),
                ..
            } => {
                let mut rendered_arguments = Vec::with_capacity(arguments.len());
                for (argument, kind) in arguments.iter().zip(&carrier.kinds) {
                    let resolved = match argument.context.term.as_ref() {
                        GoFacadeTerm::Use { .. } => match self.use_at(&argument.context)? {
                            FacadeUse::Bound { binder, .. } => {
                                self.resolve_bound_traversal(argument, *binder)?
                            }
                            _ => argument.clone(),
                        },
                        _ => argument.clone(),
                    };
                    let rendered = self.render_context(&resolved, reachability)?;
                    match (resolved.context.term.as_ref(), rendered) {
                        (GoFacadeTerm::Index(index), _) => {
                            rendered_arguments.push(index.ty.clone())
                        }
                        (GoFacadeTerm::Erased(_), _) => {
                            rendered_arguments.push(reachability.indices.erased(kind)?);
                        }
                        (_, GoRenderResult::Complete(value)) => rendered_arguments.push(value.ty),
                        (_, GoRenderResult::Cycle(target)) => {
                            return Ok(GoRenderResult::Cycle(target));
                        }
                    }
                }
                Ok(GoRenderResult::Complete(GoRenderedType::concrete(
                    carrier.applied_type(&rendered_arguments)?.as_str(),
                )))
            }
            GoNominalPlan::Host { binding, .. } => match binding {
                BoundaryHostTypeBinding::Role(role) => Ok(GoRenderResult::Complete(
                    GoRenderedType::concrete(go_role_type(*role)),
                )),
                BoundaryHostTypeBinding::Roleless => Ok(GoRenderResult::Complete(
                    GoRenderedType::erased(GoErasureReason::RolelessHost(name.clone())),
                )),
            },
            GoNominalPlan::Carrier { carrier, .. } => {
                self.render_carrier(name, carrier, arguments, reachability)
            }
            GoNominalPlan::Transparent { .. } => {
                if caller.active_newtypes.contains(name) {
                    return Ok(GoRenderResult::Cycle(name.clone()));
                }
                let payload = self.instantiate_payload_traversal(name, arguments, caller)?;
                let mut local = GoReachability {
                    recursion_probe: reachability.recursion_probe,
                    ..GoReachability::default()
                };
                self.index_type(&payload, &mut local.indices)?;
                match self.render_context(&payload, &mut local)? {
                    GoRenderResult::Complete(complete) => {
                        reachability.merge(local)?;
                        Ok(GoRenderResult::Complete(complete))
                    }
                    GoRenderResult::Cycle(target) if &target == name => {
                        Ok(GoRenderResult::Complete(GoRenderedType::erased(
                            GoErasureReason::RecursiveBoth(name.clone()),
                        )))
                    }
                    GoRenderResult::Cycle(target) => Ok(GoRenderResult::Cycle(target)),
                }
            }
        }
    }

    fn render_carrier(
        &self,
        name: &QualifiedTypeName,
        carrier: &GoNewtypeCarrier,
        arguments: &[GoFacadeTraversal],
        reachability: &mut GoReachability,
    ) -> Result<GoRenderResult, GoFacadeError> {
        reachability.carriers.insert(carrier.clone());
        if let Some(BoundaryNominalDeclaration::Newtype { type_params, .. }) =
            self.nominal_dependencies.declaration(name)
        {
            for parameter in type_params {
                reachability.indices.kind(parameter.kind())?;
            }
        }
        let mut indices = Vec::with_capacity(arguments.len());
        for argument in arguments {
            let mut index_declarations = GoIndexDeclarations::default();
            let Some(index) = self.index_type(argument, &mut index_declarations)? else {
                return Ok(GoRenderResult::Complete(GoRenderedType::erased(
                    GoErasureReason::UnboundType,
                )));
            };
            reachability
                .carrier_parameters
                .extend(index_declarations.parameters.keys().cloned());
            reachability.indices.merge(index_declarations)?;
            indices.push(index);
        }
        Ok(GoRenderResult::Complete(GoRenderedType::concrete(
            carrier.applied_type(&indices)?.as_str(),
        )))
    }

    fn resolve_application_head(
        &self,
        traversal: &GoFacadeTraversal,
        trailing: Vec<GoFacadeTraversal>,
    ) -> Result<GoResolvedHead, GoFacadeError> {
        let context = &traversal.context;
        match context.term.as_ref() {
            GoFacadeTerm::Erased(reason) => Ok(GoResolvedHead::Erased(reason.clone(), trailing)),
            GoFacadeTerm::Index(_) | GoFacadeTerm::Native(_) => Ok(GoResolvedHead::Erased(
                GoErasureReason::HigherKindedApplication,
                trailing,
            )),
            GoFacadeTerm::Use { .. } => match self.use_at(context)? {
                FacadeUse::Apply {
                    constructor, args, ..
                } => {
                    let mut arguments = Vec::with_capacity(args.len() + trailing.len());
                    for argument in args {
                        arguments.push(self.child_traversal(traversal, *argument)?);
                    }
                    arguments.extend(trailing);
                    let constructor = self.child_traversal(traversal, *constructor)?;
                    self.resolve_application_head(&constructor, arguments)
                }
                FacadeUse::Bound { binder, .. } => {
                    let substituted = self.resolve_bound_traversal(traversal, *binder)?;
                    if matches!(substituted.context.term.as_ref(), GoFacadeTerm::Erased(_)) {
                        Ok(GoResolvedHead::Erased(
                            GoErasureReason::HigherKindedApplication,
                            trailing,
                        ))
                    } else {
                        self.resolve_application_head(&substituted, trailing)
                    }
                }
                FacadeUse::Nominal { name, .. } => Ok(GoResolvedHead::Nominal {
                    name: name.clone(),
                    arguments: trailing,
                    caller: traversal.clone(),
                }),
                _ => Err(GoFacadeError::new(
                    "facade application has a non-constructor head",
                )),
            },
        }
    }

    fn collect_reachability(&self) -> Result<(GoReachability, BTreeSet<GoType>), GoFacadeError> {
        let root = self.root_facade().root_use()?;
        let root = root.traversal;
        let mut reachability = GoReachability::default();
        self.index_type(&root, &mut reachability.indices)?;
        match self.render_context(&root, &mut reachability)? {
            GoRenderResult::Complete(_) => {}
            GoRenderResult::Cycle(name) => Err(GoFacadeError::new(format!(
                "uncaught recursive facade expansion at {}.{}",
                name.module_segments().join("."),
                name.name()
            )))?,
        }
        let unselected = self.callable_entry_with_indices(false)?;
        self.collect_entry_reachability(&unselected, &mut reachability)?;
        let selected = self.callable_entry_with_indices(true)?;
        let mut selected_reachability = GoReachability::default();
        self.collect_entry_reachability(&selected, &mut selected_reachability)?;
        let carrier_parameters = std::mem::take(&mut selected_reachability.carrier_parameters);
        reachability.merge(selected_reachability)?;
        Ok((reachability, carrier_parameters))
    }

    fn collect_entry_reachability(
        &self,
        entry: &GoCallableEntry<'_, '_>,
        reachability: &mut GoReachability,
    ) -> Result<(), GoFacadeError> {
        for stage in entry.stages() {
            if let Some(stage) = stage.type_stage() {
                reachability.indices.kind(&stage.binder().kind)?;
            }
            if let Some(stage) = stage.value_stage() {
                for parameter in stage.public_parameters()? {
                    if let GoPublicParameter::Product(product) = parameter {
                        // The flat slots below omit the product a caller supplies.
                        // Record both declarations for live and sealed signatures.
                        reachability.shells.insert(product.shell.id().clone());
                        product.index_type_with_declarations(&mut reachability.indices)?;
                    }
                }
                for slot in stage.slots() {
                    self.index_type(&slot.traversal, &mut reachability.indices)?;
                    self.render_context(&slot.traversal, reachability)?;
                }
            }
        }
        self.index_type(&entry.returned.traversal, &mut reachability.indices)?;
        self.render_context(&entry.returned.traversal, reachability)?;
        Ok(())
    }

    fn install_contextual_sum_rows(
        &mut self,
        contexts: BTreeMap<GoFacadeContext, GoPreparedSumRow>,
        bindings: &GoHostBindingPlan,
    ) -> Result<(), GoFacadeError> {
        let site_frame = encode_site_frame(self.id());
        let mut rows = BTreeMap::new();
        for (ordinal, (context, prepared_row)) in contexts.into_iter().enumerate() {
            let ordinal = u64::try_from(ordinal).map_err(|_| {
                GoFacadeError::new("one site has more contextual sum uses than fit in u64")
            })?;
            let name = go_identifier(format!("kioSumUse_{site_frame}_U{ordinal}"))?;
            let (host_declarations, host_arguments): (Vec<_>, Vec<_>) = bindings
                .parameters_for(&prepared_row.concrete_type)
                .map(|parameter| {
                    (
                        format!("{} {}", parameter.name, parameter.constraint),
                        parameter.name.to_string(),
                    )
                })
                .unzip();
            let indices = prepared_row.indices;
            let arguments = indices
                .values()
                .map(|index| index.ty.to_string())
                .collect::<Vec<_>>();
            let declarations = indices
                .values()
                .map(|index| format!("{} KioIndexKind_{}", index.ty, index::kind_key(&index.kind)))
                .collect::<Vec<_>>();
            rows.insert(
                context,
                GoContextualSumRow {
                    ordinal,
                    name,
                    concrete_type: prepared_row.concrete_type,
                    type_arguments: append_type_parameters(
                        &append_type_parameters("", &host_arguments),
                        &arguments,
                    ),
                    type_declaration: append_type_parameters(
                        &append_type_parameters("", &host_declarations),
                        &declarations,
                    ),
                },
            );
        }
        self.contextual_sum_rows = rows;
        Ok(())
    }
}

#[cfg(all(test, feature = "surface"))]
mod prepared_tests {
    use super::*;
    use crate::ast::Routed;
    use crate::pass::full::FullPipeline;
    use crate::pass::parser::{parse, parse_package_file, parse_signature_file};
    use crate::pass::resolve::{Package, PackageFileEntry};
    use crate::pass::structural_recovery;
    use crate::pass::typecheck_full::check_package;
    use crate::pipeline::Pipeline;
    use std::path::{Path, PathBuf};

    const I32_HOST: &str = "I32";

    fn package(source: &str) -> Package<Routed> {
        package_sources(&[("api", source)], "api;")
    }

    fn package_sources(sources: &[(&str, &str)], bridge: &str) -> Package<Routed> {
        let parsed = sources
            .iter()
            .map(|(name, source)| {
                (
                    PathBuf::from(format!("{name}.kio")),
                    parse(source).expect("parse facade test module"),
                )
            })
            .collect();
        let package_source =
            format!("pkg pkg; build {{ target go {{ out \"out/go/\"; }} }} bridge {{ {bridge} }}");
        let package_file =
            parse_package_file(&package_source, None).expect("parse facade test package file");
        let (modules, package_file) =
            FullPipeline::lower_package(parsed, Some(package_file)).expect("lower package");
        let package_file = package_file.map(|package_file| PackageFileEntry {
            file_path: PathBuf::from("pkg.pkg.kio"),
            package_name: "pkg".to_owned(),
            package_file,
        });
        let package = Package::build(Path::new(""), modules, package_file)
            .expect("build facade test package");
        package.resolve_imports().expect("resolve facade test uses");
        package
            .check_in_body_resolution()
            .expect("check facade test body resolution");
        let prime = check_package(&package).expect("typecheck facade test package");
        crate::pass::route::route_package(&structural_recovery::recover_package(&prime))
    }

    fn host_site(name: &str) -> BoundaryFacadeSiteId {
        BoundaryFacadeSiteId::new(
            vec!["api".to_owned()],
            BoundaryFacadeSiteOwner::HostFunction {
                name: name.to_owned(),
            },
        )
        .expect("valid host test site")
    }

    fn newtype_site(newtype: &str, member: &str, projector: bool) -> BoundaryFacadeSiteId {
        let owner = if projector {
            BoundaryFacadeSiteOwner::NewtypeProjector {
                newtype: newtype.to_owned(),
                member: member.to_owned(),
            }
        } else {
            BoundaryFacadeSiteOwner::NewtypeConstructor {
                newtype: newtype.to_owned(),
                member: member.to_owned(),
            }
        };
        BoundaryFacadeSiteId::new(vec!["api".to_owned()], owner).expect("valid newtype test site")
    }

    fn live_entry<'site, 'source>(
        catalog: &'site GoFacadeCatalog<'source>,
        name: &str,
    ) -> GoLiveCallableEntry<'site, 'source> {
        catalog
            .site(&host_site(name))
            .expect("prepared Go host site")
            .live()
            .expect("live Go host site")
            .callable_entry()
            .expect("paired Go callable entry")
    }

    fn first_value_slots<'entry, 'site, 'source>(
        entry: &'entry GoLiveCallableEntry<'site, 'source>,
    ) -> &'entry [GoLiveFacadeUseRef<'site, 'source>] {
        entry
            .stages()
            .iter()
            .find_map(|stage| stage.value_stage().map(GoLiveValueHeadStage::slots))
            .expect("one value head")
    }

    fn assert_erased_binder_context(cursor: &GoFacadeUseRef<'_, '_>, expected: &[FacadeBinderId]) {
        let expected = expected.iter().copied().collect::<BTreeSet<_>>();
        let GoFacadeTerm::Use { substitutions, .. } = cursor.traversal.context.term.as_ref() else {
            panic!("a callable-cut cursor retains its semantic source")
        };
        assert_eq!(
            substitutions.keys().copied().collect::<BTreeSet<_>>(),
            expected
        );
        assert_eq!(
            cursor
                .traversal
                .bound_args
                .keys()
                .copied()
                .collect::<BTreeSet<_>>(),
            expected
        );
        for binder in expected {
            assert!(matches!(
                substitutions[&binder].term.as_ref(),
                GoFacadeTerm::Erased(GoErasureReason::UnboundType)
            ));
            assert!(matches!(
                cursor.traversal.bound_args[&binder].context.term.as_ref(),
                GoFacadeTerm::Erased(GoErasureReason::UnboundType)
            ));
        }
    }

    #[test]
    fn traversal_distinguishes_finite_nesting_from_demanded_cycles() {
        let package = package(
            "mod api; host type I32 role(i32); pub type { Id[A]: A { pub mk; pub get; }; }; pub type { Const[A]: . { pub mk; pub get; }; }; pub rec type { Self_cycle: Self_cycle { pub mk; pub get; }; }; rec { pub type { Left: Right { pub mk; pub get; }; }; pub type { Right: Left { pub mk; pub get; }; }; } rec { pub type { Cut: Carrier { pub mk; pub get; }; }; pub type { Carrier: Cut { pub mk; get; }; }; } host fn nested(value: Id[Id[I32]]) -> Id[Id[I32]]; host fn constant(value: Const[Self_cycle]) -> Const[Self_cycle]; host fn self_recursive(value: Self_cycle) -> Self_cycle; host fn mutual_recursive(value: Left) -> Left; host fn carrier_cut(value: Cut) -> Cut;",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare recursive facade sites");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize recursive Go facades");

        for cursor in first_value_slots(&live_entry(&catalog, "nested")) {
            assert_eq!(cursor.boundary_type().unwrap().as_str(), I32_HOST);
        }
        assert_eq!(
            live_entry(&catalog, "nested")
                .returned()
                .boundary_type()
                .unwrap()
                .as_str(),
            I32_HOST
        );
        assert_eq!(
            first_value_slots(&live_entry(&catalog, "constant"))[0]
                .boundary_type()
                .unwrap()
                .as_str(),
            "Unit"
        );
        for name in ["self_recursive", "mutual_recursive"] {
            assert!(
                first_value_slots(&live_entry(&catalog, name))[0]
                    .boundary_type()
                    .unwrap()
                    .as_str()
                    .starts_with("KioNewtype_M")
            );
        }
        let carrier_type = first_value_slots(&live_entry(&catalog, "carrier_cut"))[0]
            .boundary_type()
            .unwrap();
        assert!(carrier_type.as_str().starts_with("KioNewtype_M"));
    }

    #[test]
    fn recursive_skin_identity_is_root_order_and_extension_invariant() {
        let declarations = "mod api; host type I32 role(i32); rec { pub type { Left[A]: (. | (A & Right[A])) { pub mk; pub get; }; }; pub type { Right[A]: (. | (A & Left[A])) { pub mk; pub get; }; }; }";
        let left = "host fn left(value: Left[I32]) -> Left[I32];";
        let right = "host fn right(value: Right[I32]) -> Right[I32];";
        let extension = "pub rec type { Other[A]: (. | Other[A]) { pub mk; pub get; }; };";
        let mut observed = Vec::new();
        for roots in [
            left.to_owned(),
            format!("{left} {right}"),
            format!("{right} {left} {extension}"),
        ] {
            let package = package(&format!("{declarations} {roots}"));
            let prepared = PreparedBoundaryCallableSites::collect_live(&package)
                .expect("prepare recursive roots");
            let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize recursive roots");
            let site = catalog.site(&host_site("left")).unwrap();
            let identities = site
                .recursive_skins
                .iter()
                .map(|(name, carrier)| (name.clone(), carrier.clone()))
                .collect::<BTreeMap<_, _>>();
            observed.push((
                site.semantic_root().unwrap().boundary_type().unwrap(),
                identities,
            ));
        }
        assert_eq!(observed[0], observed[1]);
        assert_eq!(observed[0], observed[2]);
        assert_eq!(observed[0].1.len(), 2);
    }

    #[test]
    fn hkt_partial_head_restores_captured_provenance() {
        let package = package(
            "mod api; host type I32 role(i32); pub type { Id[A]: A { pub mk; pub get; }; }; pub type { N[*F][A]: F[A] { pub mk; pub get; }; }; host fn hkt(value: N[N[Id]][ I32]) -> N[N[Id]][ I32];",
        );
        let prepared =
            PreparedBoundaryCallableSites::collect_live(&package).expect("prepare HKT facade site");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize HKT Go facade");
        let entry = live_entry(&catalog, "hkt");
        assert_eq!(
            first_value_slots(&entry)[0]
                .boundary_type()
                .unwrap()
                .as_str(),
            I32_HOST
        );
        assert_eq!(entry.returned().boundary_type().unwrap().as_str(), I32_HOST);
    }

    #[test]
    fn live_transparent_bound_uses_pair_actions_from_the_resolved_source() {
        let package = package(
            "mod api; host type I32 role(i32); pub type { Id[A]: A { pub mk; pub get; }; }; host fn wrapped_function(value: Id[I32 -> I32]) -> .; host fn wrapped_forall(value: Id[[A] A -> A]) -> .;",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare transparent action facade sites");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize transparent action Go facades");

        let function_entry = live_entry(&catalog, "wrapped_function");
        let function_payload = match first_value_slots(&function_entry)[0].view().unwrap() {
            GoLiveFacadeUseView::Transparent { payload, .. } => payload,
            _ => panic!("Id(Function) must expose its transparent payload"),
        };
        let function_bound_source = function_payload.unresolved_source().cloned().unwrap();
        match function_payload.view().unwrap() {
            GoLiveFacadeUseView::Function {
                semantic, layout, ..
            } => {
                assert_ne!(&function_bound_source, semantic.source());
                assert_eq!(layout.facade_slot_count(), 1);
            }
            _ => panic!("Id(Function) must resolve its bound payload to Function"),
        }

        let forall_entry = live_entry(&catalog, "wrapped_forall");
        let forall_payload = match first_value_slots(&forall_entry)[0].view().unwrap() {
            GoLiveFacadeUseView::Transparent { payload, .. } => payload,
            _ => panic!("Id(Forall) must expose its transparent payload"),
        };
        let forall_bound_source = forall_payload.unresolved_source().cloned().unwrap();
        match forall_payload.view().unwrap() {
            GoLiveFacadeUseView::Forall { semantic, .. } => {
                assert_ne!(&forall_bound_source, semantic.source());
            }
            _ => panic!("Id(Forall) must resolve its bound payload to Forall"),
        }
    }

    #[test]
    fn ignored_transparent_argument_does_not_seed_root_shell_inventory() {
        let package = package(
            "mod api; host type I32 role(i32); pub type { Const[A]: . { pub mk; pub get; }; }; host fn ignore(value: Const[I32 & I32]) -> Const[I32 & I32];",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare lazy facade site");
        assert!(
            prepared
                .shells()
                .any(|shell| shell.kind() == FacadeKind::Product)
        );
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize lazy Go facade");
        assert!(
            catalog
                .shells()
                .all(|shell| shell.id().kind() != FacadeKind::Product)
        );
        assert!(
            !catalog
                .render_declarations()
                .unwrap()
                .contains("type Product")
        );
    }

    #[test]
    fn contextual_sum_rows_are_site_local_and_instantiation_exact() {
        let package = package(
            "mod api; host type I32 role(i32); host type Str role(str); host fn sums(value: ((I32 | Str) & (Str | I32))) -> .;",
        );
        let prepared =
            PreparedBoundaryCallableSites::collect_live(&package).expect("prepare contextual sums");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize contextual sums");
        let site = catalog.site(&host_site("sums")).expect("sum site");
        assert_eq!(site.contextual_sum_rows.len(), 2);
        let names = site
            .contextual_sum_rows
            .values()
            .map(|row| row.name.clone())
            .collect::<BTreeSet<_>>();
        let concrete = site
            .contextual_sum_rows
            .values()
            .map(|row| row.concrete_type.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), 2);
        assert_eq!(concrete.len(), 2);

        let declarations = catalog.render_declarations().unwrap();
        for name in &names {
            assert!(
                declarations.contains(&format!("type {name}[")),
                "contextual rows that mention exact host roots must declare those roots as type parameters: {declarations}"
            );
        }
        let root = site.semantic_root().unwrap();
        let function = match root.view().unwrap() {
            GoFacadeUseView::Function(function) => function,
            _ => panic!("host function root must remain a Function facade"),
        };
        for slot in function.slots() {
            let sum = match slot.view().unwrap() {
                GoFacadeUseView::Sum(sum) => sum,
                _ => panic!("flattened host-function slots must retain contextual sums"),
            };
            assert!(
                sum.row_alias().as_str().contains('['),
                "contextual row uses must instantiate their exact host-root parameters"
            );
        }
    }

    #[test]
    fn nominal_projection_preserves_an_opaque_payload_of_a_transparent_outer() {
        let package = package(
            "mod api; pub type { Hidden: . { mk; get; }; }; pub type { Outer: Hidden { pub mk; pub get; }; }; type { Private_outer: Hidden { pub mk; pub get; }; };",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare nested nominal visibility");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize nested nominal visibility");
        let name = |leaf| QualifiedTypeName::new(vec!["api".to_owned()], leaf).unwrap();
        assert_eq!(
            catalog.construct_nominal(&name("Outer"), "hidden"),
            "hidden"
        );
        assert_eq!(
            catalog.project_nominal(&name("Outer"), "hidden", "host"),
            "hidden"
        );
        assert_eq!(
            catalog.project_nominal(&name("Hidden"), "hidden", "host"),
            "kioNominalPayload(host, hidden)"
        );
        assert_eq!(
            catalog.construct_nominal(&name("Private_outer"), "hidden"),
            "kioSealedValue{value: hidden}"
        );
        assert_eq!(
            catalog.project_nominal(&name("Private_outer"), "outer", "host"),
            "kioNominalPayload(host, outer)"
        );
    }

    #[test]
    fn paired_entry_consumes_interleaved_heads_once() {
        let package = package(
            "mod api; host type I32 role(i32); host fn staged[A](first: I32)[B](second: I32) -> I32;",
        );
        let prepared =
            PreparedBoundaryCallableSites::collect_live(&package).expect("prepare staged facade");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize staged facade");
        let live = catalog.site(&host_site("staged")).unwrap().live().unwrap();
        let entry = live.callable_entry().unwrap();
        assert_eq!(entry.stages().len(), 4);
        let first_type = entry.stages()[0].type_stage().unwrap();
        first_type.require_invoke_nullary();
        assert_eq!(first_type.binder().name, "A");
        assert!(entry.stages()[1].value_stage().is_some());
        let second_type = entry.stages()[2].type_stage().unwrap();
        second_type.require_invoke_nullary();
        assert_eq!(second_type.binder().name, "B");
        assert!(entry.stages()[3].value_stage().is_some());
        assert_eq!(entry.returned().boundary_type().unwrap().as_str(), I32_HOST);
    }

    #[test]
    fn ordinary_church_payload_does_not_mint_existential_projector_capability() {
        let package = package(
            "mod api; pub type { Church: [R] ([Hidden] . -> R) -> R { pub mk; pub get; }; };",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare ordinary Church-shaped newtype sites");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize ordinary Church-shaped facade");
        let live = catalog
            .site(&newtype_site("Church", "get", true))
            .expect("ordinary Church-shaped projector site")
            .live()
            .expect("ordinary Church-shaped projector is live");
        let member = live
            .newtype_member_entry()
            .expect("validate ordinary Church-shaped projector");

        assert!(matches!(&member, GoLiveNewtypeMemberEntry::Projector(_)));
        assert_eq!(member.public_parameters().unwrap().len(), 1);
        assert!(std::ptr::eq(member.result(), member.entry().returned()));
        assert!(matches!(
            member.entry().returned().view().unwrap(),
            GoLiveFacadeUseView::Forall { .. }
        ));
    }

    #[test]
    fn existential_member_capability_owns_identity_and_right_spine_cuts() {
        let package = package(
            "mod api; pub type { Single <Hidden>: Hidden { pub mk; pub get; }; }; pub type { Packed[A] <Hidden> <Secret>: A & Hidden & Secret { pub mk; pub get; }; };",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare existential newtype sites");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize existential newtype facades");

        let single = catalog
            .site(&newtype_site("Single", "get", true))
            .expect("identity existential projector site")
            .live()
            .expect("identity existential projector is live")
            .newtype_member_entry()
            .expect("validate identity existential projector");
        let GoLiveNewtypeMemberEntry::ExistentialProjector(single_projector) = &single else {
            panic!("identity existential projector must have its nominal-derived class");
        };
        let single_parameters = single.public_parameters().unwrap();
        assert_eq!(single_parameters.len(), 2);
        let GoPublicParameter::Value(continuation) = &single_parameters[1] else {
            panic!("the continuation is one function-valued public argument")
        };
        assert_eq!(
            continuation.source(),
            single_projector.continuation().semantic().source()
        );
        assert!(std::ptr::eq(
            single.result(),
            single_projector.selected_result()
        ));
        let single_payload_function = match single_projector.continuation().view().unwrap() {
            GoLiveFacadeUseView::Forall { semantic, result } => {
                assert_eq!(semantic.binder_metadata().name, "Hidden");
                result
            }
            _ => panic!("identity continuation must retain its existential Forall"),
        };
        match single_payload_function.view().unwrap() {
            GoLiveFacadeUseView::Function {
                layout,
                slots,
                result,
                ..
            } => {
                assert_eq!(slots.len(), 1);
                assert_eq!(layout.body_abi_arity(), 1);
                assert_eq!(layout.source_params().len(), 1);
                assert_eq!(layout.source_params()[0].facade_slots(), 0..1);
                assert_eq!(
                    layout.source_params()[0].adapter(),
                    CallableSourceParamAdapter::Identity
                );
                assert!(matches!(
                    result.view().unwrap(),
                    GoLiveFacadeUseView::Erased {
                        reason: GoErasureReason::UnboundType,
                        ..
                    }
                ));
            }
            _ => panic!("identity continuation must end in its payload Function"),
        }

        let packed = catalog
            .site(&newtype_site("Packed", "get", true))
            .expect("right-spine existential projector site")
            .live()
            .expect("right-spine existential projector is live")
            .newtype_member_entry()
            .expect("validate right-spine existential projector");
        let GoLiveNewtypeMemberEntry::ExistentialProjector(packed_projector) = &packed else {
            panic!("right-spine existential projector must have its nominal-derived class");
        };
        assert_eq!(packed.entry().stages().len(), 2);
        assert_eq!(
            packed.entry().stages()[0]
                .type_stage()
                .expect("generic projector universal head")
                .binder()
                .name,
            "A"
        );
        assert_eq!(packed.public_parameters().unwrap().len(), 2);

        let mut packed_payload_function = packed_projector.continuation().clone();
        for expected in ["Hidden", "Secret"] {
            packed_payload_function = match packed_payload_function.view().unwrap() {
                GoLiveFacadeUseView::Forall { semantic, result } => {
                    assert_eq!(semantic.binder_metadata().name, expected);
                    result
                }
                _ => panic!("right-spine continuation lost existential Forall {expected}"),
            };
        }
        match packed_payload_function.view().unwrap() {
            GoLiveFacadeUseView::Function {
                layout,
                slots,
                result,
                ..
            } => {
                assert_eq!(slots.len(), 3);
                assert!(
                    slots
                        .iter()
                        .all(|slot| slot.boundary_type().unwrap().as_str() == "Value")
                );
                assert_eq!(layout.body_abi_arity(), 1);
                assert_eq!(layout.source_params().len(), 1);
                assert_eq!(layout.source_params()[0].facade_slots(), 0..3);
                assert_eq!(
                    layout.source_params()[0].adapter(),
                    CallableSourceParamAdapter::RightNest
                );
                assert!(matches!(
                    result.view().unwrap(),
                    GoLiveFacadeUseView::Erased {
                        reason: GoErasureReason::UnboundType,
                        ..
                    }
                ));
            }
            _ => panic!("right-spine continuation must end in its payload Function"),
        }

        let constructor = catalog
            .site(&newtype_site("Packed", "mk", false))
            .expect("existential constructor site")
            .live()
            .expect("existential constructor is live")
            .newtype_member_entry()
            .expect("validate existential constructor");
        assert!(matches!(
            &constructor,
            GoLiveNewtypeMemberEntry::Constructor(_)
        ));
        assert_eq!(constructor.entry().stages().len(), 4);
        let type_head_names = constructor.entry().stages()[..3]
            .iter()
            .map(|stage| {
                stage
                    .type_stage()
                    .expect("constructor owner type head")
                    .binder()
                    .name
                    .as_str()
            })
            .collect::<Vec<_>>();
        assert_eq!(type_head_names, ["A", "Hidden", "Secret"]);
        assert_eq!(constructor.public_parameters().unwrap().len(), 1);
    }

    #[test]
    fn existential_projector_accepts_a_canonical_nullary_unit_payload() {
        let package = package(
            "mod api; pub type Erased[A] = .; pub type { Empty <Hidden>: Erased[Hidden] { pub mk; pub get; }; };",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare nullary existential projector");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize nullary existential projector");
        let member = catalog
            .site(&newtype_site("Empty", "get", true))
            .expect("nullary existential projector site")
            .live()
            .expect("nullary existential projector is live")
            .newtype_member_entry()
            .expect("validate nullary existential projector");
        let GoLiveNewtypeMemberEntry::ExistentialProjector(projector) = member else {
            panic!("nullary existential projector must retain its existential capability");
        };
        let payload_function = match projector.continuation().view().unwrap() {
            GoLiveFacadeUseView::Forall { result, .. } => result,
            _ => panic!("nullary existential continuation must retain its binder"),
        };
        match payload_function.view().unwrap() {
            GoLiveFacadeUseView::Function { layout, slots, .. } => {
                assert!(slots.is_empty());
                assert_eq!(layout.source_param_count(), 0);
                assert_eq!(layout.body_abi_arity(), 0);
                assert!(layout.source_params().is_empty());
            }
            _ => panic!("nullary existential continuation must end in a Function"),
        }
    }

    #[test]
    fn canonical_unit_source_is_nullary_after_recovery() {
        let package = package(
            "mod api; host type I32 role(i32); host fn abi_zero() -> .; host fn explicit_unit(value: .) -> .; host fn grouped(first: I32, rest: I32 & I32) -> .;",
        );
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare zero-argument facade sites");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize zero-argument Go facades");

        fn value_capability<'entry, 'site, 'source>(
            entry: &'entry GoLiveCallableEntry<'site, 'source>,
        ) -> &'entry GoLiveValueHeadStage<'site, 'source> {
            entry
                .stages()
                .iter()
                .find_map(GoLiveHeadStage::value_stage)
                .expect("one opaque live value-head capability")
        }

        let zero_entry = live_entry(&catalog, "abi_zero");
        let zero = value_capability(&zero_entry);
        assert!(zero.slots().is_empty());
        assert!(zero.source_groups().unwrap().is_empty());

        let unit_entry = live_entry(&catalog, "explicit_unit");
        let unit = value_capability(&unit_entry);
        assert!(unit.slots().is_empty());
        assert!(unit.source_groups().unwrap().is_empty());

        let grouped_entry = live_entry(&catalog, "grouped");
        let grouped = value_capability(&grouped_entry);
        assert_eq!(grouped.slots().len(), 3);
        let grouped_sources = grouped.source_groups().unwrap();
        assert_eq!(grouped_sources.len(), 2);
        match grouped_sources[0].view() {
            GoLiveValueSourceGroupView::Identity(slot) => {
                assert!(std::ptr::eq(slot, &grouped.slots()[0]));
            }
            _ => panic!("the first source parameter must bind its identity slot"),
        }
        match grouped_sources[1].view() {
            GoLiveValueSourceGroupView::RightNest(slots) => {
                assert_eq!(slots.len(), 2);
                assert!(std::ptr::eq(slots.as_ptr(), grouped.slots()[1..].as_ptr()));
            }
            _ => panic!("the final product parameter must bind its right-nested slots"),
        }
    }

    #[test]
    fn retained_semantic_entry_contextualizes_interleaved_heads_without_execution() {
        let package = package("mod api;");
        let signature = parse_signature_file(
            r#"sig pkg v(2);
v(1) {
  nonbreaking {
    add {
      mod api {
        host fn old[A](first: A)[B](second: B & A) -> A & B;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.old;

    }
  }
}
"#,
            None,
        )
        .expect("parse retained semantic-entry signature");
        let replayed =
            crate::sig::replay(&signature).expect("replay retained semantic-entry signature");
        let prepared = PreparedBoundaryCallableSites::collect(&package, Some(&replayed))
            .expect("prepare retained semantic-entry site");
        let catalog =
            GoFacadeCatalog::prepare(&prepared).expect("realize retained semantic-entry facade");
        let site = catalog.site(&host_site("old")).expect("retained old host");

        assert!(site.live().is_none());
        assert!(
            site.live()
                .map(|live| live.newtype_member_entry())
                .is_none()
        );
        assert_eq!(catalog.live_sites().count(), 0);
        let entry = site
            .callable_entry()
            .expect("contextualize retained semantic callable entry");
        assert_eq!(entry.stages().len(), 4);

        let first_type = entry.stages()[0]
            .type_stage()
            .expect("first retained head is type-valued");
        assert_eq!(first_type.binder().name, "A");
        let first_value = entry.stages()[1]
            .value_stage()
            .expect("second retained head is value-valued");
        assert_eq!(first_value.slots().len(), 1);
        assert_eq!(
            first_value.slots()[0].boundary_type().unwrap().as_str(),
            "Value"
        );
        assert_erased_binder_context(first_value.slots().first().unwrap(), &[first_type.id()]);

        let second_type = entry.stages()[2]
            .type_stage()
            .expect("third retained head is type-valued");
        assert_eq!(second_type.binder().name, "B");
        assert_ne!(first_type.id(), second_type.id());
        let second_value = entry.stages()[3]
            .value_stage()
            .expect("fourth retained head is value-valued");
        assert_eq!(second_value.slots().len(), 2);
        assert!(
            second_value
                .slots()
                .iter()
                .all(|slot| slot.boundary_type().unwrap().as_str() == "Value")
        );
        for slot in second_value.slots() {
            assert_erased_binder_context(slot, &[first_type.id(), second_type.id()]);
        }

        let returned_type = entry.returned().boundary_type().unwrap();
        assert!(returned_type.as_str().ends_with("[Value, Value]"));
        assert_erased_binder_context(entry.returned(), &[first_type.id(), second_type.id()]);
        match entry.returned().view().unwrap() {
            GoFacadeUseView::Product(product) => {
                assert_eq!(product.fields().len(), 2);
                assert!(
                    product.fields().iter().all(|field| {
                        field.payload().boundary_type().unwrap().as_str() == "Value"
                    })
                );
            }
            _ => panic!("retained callable return must remain its contextual Product"),
        }
    }

    #[test]
    fn retained_compound_and_carrier_emit_declarations_but_no_live_site() {
        let package = package("mod api;");
        let signature = parse_signature_file(
            r#"sig pkg v(2);
v(1) {
  nonbreaking {
    add {
      mod api {
        type { Carrier: . { pub mk; get; }; };
        host fn old(value: (. | (. & Carrier))) -> .;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.Carrier;
        api.old;

    }
  }
}
"#,
            None,
        )
        .expect("parse retained facade signature");
        let replayed = crate::sig::replay(&signature).expect("replay retained facade signature");
        let prepared = PreparedBoundaryCallableSites::collect(&package, Some(&replayed))
            .expect("prepare retained facade site");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize retained Go facade");

        assert_eq!(catalog.live_sites().count(), 0);
        let old = catalog.site(&host_site("old")).expect("retained old host");
        assert!(old.live().is_none());
        assert!(old.semantic_root().is_ok());
        let product_name = catalog
            .shells()
            .find(|shell| shell.id().kind() == FacadeKind::Product)
            .expect("retained nested product shell")
            .name()
            .to_string();
        let sum_name = catalog
            .shells()
            .find(|shell| shell.id().kind() == FacadeKind::Sum)
            .expect("retained root sum shell")
            .row_name()
            .unwrap()
            .to_string();
        assert_eq!(catalog.carriers().count(), 1);
        let declarations = catalog.render_declarations().unwrap();
        assert!(declarations.contains(&format!("type {product_name}[")));
        assert!(declarations.contains(&format!("type {sum_name}[")));
        assert!(declarations.contains("type KioNewtype_M"));
    }

    #[test]
    fn bridged_opaque_inventory_emits_carrier_without_callable_sites() {
        let package = package("mod api; pub type { Opaque: . { mk; get; }; };");
        let prepared = PreparedBoundaryCallableSites::collect_live(&package)
            .expect("prepare opaque-only inventory");
        let catalog = GoFacadeCatalog::prepare(&prepared).expect("realize opaque-only inventory");
        assert_eq!(catalog.sites().count(), 0);
        assert_eq!(catalog.carriers().count(), 1);
        let declarations = catalog.render_declarations().unwrap();
        assert_eq!(declarations.matches("type KioNewtype_M").count(), 1);
        assert!(declarations.contains("struct {"));
    }

    #[test]
    fn unrelated_same_leaf_inventory_only_adds_its_identity_derived_carrier() {
        let api = "mod api; host type I32 role(i32); pub type { Token: . { mk; get; }; }; host fn stable(value: (I32 | Token)) -> (I32 | Token);";
        let base_package = package(api);
        let base_prepared = PreparedBoundaryCallableSites::collect_live(&base_package)
            .expect("prepare base open-world facade");
        let base =
            GoFacadeCatalog::prepare(&base_prepared).expect("realize base open-world facade");

        let extended_package = package_sources(
            &[
                ("api", api),
                ("other", "mod other; pub type { Token: . { mk; get; }; };"),
            ],
            "api; other;",
        );
        let extended_prepared = PreparedBoundaryCallableSites::collect_live(&extended_package)
            .expect("prepare extended open-world facade");
        let extended = GoFacadeCatalog::prepare(&extended_prepared)
            .expect("realize extended open-world facade");

        let base_site = base.site(&host_site("stable")).unwrap();
        let extended_site = extended.site(&host_site("stable")).unwrap();
        assert_eq!(
            base_site.semantic_root().unwrap().boundary_type().unwrap(),
            extended_site
                .semantic_root()
                .unwrap()
                .boundary_type()
                .unwrap()
        );
        assert_eq!(
            base_site
                .contextual_sum_rows
                .values()
                .map(|row| (&row.name, &row.concrete_type))
                .collect::<Vec<_>>(),
            extended_site
                .contextual_sum_rows
                .values()
                .map(|row| (&row.name, &row.concrete_type))
                .collect::<Vec<_>>()
        );
        for (scope, name, owner) in base.claims().iter() {
            assert_eq!(extended.claims().owner(scope, name), Some(owner));
        }
        assert_eq!(base.carriers().count(), 1);
        assert_eq!(extended.carriers().count(), 2);
        assert!(
            extended.render_declarations().unwrap().len()
                > base.render_declarations().unwrap().len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn qualified(module: &[&str], name: &str) -> QualifiedTypeName {
        QualifiedTypeName::new(
            module.iter().map(|segment| (*segment).to_owned()).collect(),
            name,
        )
        .expect("nonempty qualified test identity")
    }

    fn positional_shell(kind: FacadeKind, arity: u64) -> FacadeShellId {
        FacadeShellId::new(
            kind,
            (0..arity)
                .map(|index| SemanticKey::Positional { index })
                .collect(),
        )
    }

    #[test]
    fn host_carrier_views_are_readable_without_changing_private_identity() {
        let named = |module: &[&str], name| {
            GoHostTypeCarrier::new(
                &qualified(module, name),
                vec![crate::ast::Kind::Star],
                GoDeclarationProvenance::Live,
                &BTreeMap::new(),
            )
            .expect("host carrier")
        };
        let carrier = named(&["api"], "Box");
        assert_eq!(carrier.public_type().as_str(), "Box");
        assert_eq!(carrier.native_constructor().as_str(), "UnsafeBoxFromNative");
        assert_eq!(
            carrier.identity_field.as_str(),
            "kioHostTypeMarker_M1_C3_apiN3_Box"
        );
        let paths = [
            named(&["a", "b"], "Box"),
            named(&["a_b"], "Box"),
            named(&["a_", "b"], "Box"),
            named(&["a", "_b"], "Box"),
            named(&["a", "b"], "_Box"),
        ];
        let names = paths
            .iter()
            .map(|carrier| carrier.identity_field.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(names.len(), paths.len());
        assert_eq!(carrier.public_type(), named(&["api"], "Box").public_type());
    }

    #[test]
    fn carrier_codec_preserves_complete_qname_and_word_boundaries() {
        let flat = GoNewtypeCarrier::new(&qualified(&["a_b"], "Token")).unwrap();
        let nested = GoNewtypeCarrier::new(&qualified(&["a", "b"], "Token")).unwrap();
        let underscore = GoNewtypeCarrier::new(&qualified(&["a"], "T_oken")).unwrap();
        let affixed = GoNewtypeCarrier::new(&qualified(&["a"], "_Token_")).unwrap();

        assert_ne!(flat.public_type(), nested.public_type());
        assert_ne!(flat.public_type(), underscore.public_type());
        assert_ne!(underscore.public_type(), affixed.public_type());
        assert!(flat.public_type().as_str().starts_with("KioNewtype_M"));
        assert!(underscore.public_type().as_str().contains("N5_TOken"));
        assert!(affixed.public_type().as_str().contains("N9__uToken_u"));

        let same = GoNewtypeCarrier::new(&qualified(&["a_b"], "Token")).unwrap();
        assert_eq!(flat, same);
    }

    #[test]
    fn nullary_skins_keep_declaration_owned_canonical_storage_private() {
        let left = GoNewtypeCarrier::new(&qualified(&["left"], "Token")).unwrap();
        let right = GoNewtypeCarrier::new(&qualified(&["right"], "Token")).unwrap();
        let mut declarations = String::new();
        left.render_declaration(&mut declarations);
        right.render_declaration(&mut declarations);

        assert!(declarations.contains(&format!("type {} struct {{", left.public_type())));
        assert!(!declarations.contains(&format!("type {} interface", left.public_type())));
        assert!(declarations.contains("[0]struct{}"));
        assert_ne!(left.identity_field, right.identity_field);
        assert_eq!(left.value_accessor(), right.value_accessor());
        for carrier in [&left, &right] {
            assert!(declarations.contains(&format!(
                "func (value {}) {}() any",
                carrier.storage_type(),
                carrier.value_accessor()
            )));
        }
        assert_ne!(left.storage_type(), left.public_type());
        let boundary_type = GoType::new(left.public_type().as_str());
        assert_eq!(
            left.render_out(&boundary_type, "raw", "host"),
            format!(
                "{}{{body: (kioDeferredBodyValue(host, raw)).({})}}",
                left.public_type(),
                left.storage_type()
            )
        );
        assert_eq!(left.render_in("wrapped"), "(wrapped).body");

        assert!(
            !declarations
                .lines()
                .find(|line| line.starts_with(&format!("type {} ", left.public_type())))
                .unwrap()
                .contains('[')
        );
    }

    #[test]
    fn sum_support_has_valid_zero_and_row_dependent_storage() {
        let mut declaration = String::new();
        render_sum_support(&mut declaration);

        assert!(declaration.contains("zeroCase(R) kioCaseMarker"));
        assert!(declaration.contains("phantom [0]*R"));
        assert!(declaration.contains("if value.stored != nil"));
        assert!(declaration.contains("return row.zeroCase(row)"));
        assert!(declaration.contains("func (value KioSum[R]) Case() kioCaseMarker"));
    }

    #[test]
    fn sum_shell_zero_is_first_arm_and_helpers_are_row_anchored() {
        let shell = GoFacadeShell::new(&positional_shell(FacadeKind::Sum, 2)).unwrap();
        let mut shell_declaration = String::new();
        shell.render_declaration(&mut shell_declaration).unwrap();
        assert!(shell_declaration.contains("zeroCase(_ SumRow[T0, T1])"));
        assert!(shell_declaration.contains("kioSum_K0_CaseValue[SumRow[T0, T1], T0]{}"));

        let key = &shell.sum_keys[0];
        let mut key_declaration = String::new();
        key.render_declaration(&mut key_declaration);
        assert!(key_declaration.contains("kioSum_K0_CaseMarker(R)"));
        assert!(
            key_declaration
                .contains("func NewSumCase1[R kioSum_K0_Row[R, P], P any](value P) KioSum[R]")
        );
    }

    #[test]
    fn equal_arm_keys_share_linear_helpers_but_rows_keep_cases_separate() {
        let alpha = GoFacadeShell::new(&FacadeShellId::new(
            FacadeKind::Sum,
            vec![
                SemanticKey::Bare {
                    name: "Shared".to_owned(),
                },
                SemanticKey::Bare {
                    name: "Alpha".to_owned(),
                },
            ],
        ))
        .unwrap();
        let beta = GoFacadeShell::new(&FacadeShellId::new(
            FacadeKind::Sum,
            vec![
                SemanticKey::Bare {
                    name: "Shared".to_owned(),
                },
                SemanticKey::Bare {
                    name: "Beta".to_owned(),
                },
            ],
        ))
        .unwrap();
        assert_eq!(alpha.sum_keys[0], beta.sum_keys[0]);
        assert_ne!(alpha.row_name(), beta.row_name());

        let helper = &alpha.sum_keys[0];
        let alpha_case = apply_go_type(
            helper.public_case.as_str(),
            &[
                GoType::new(alpha.row_name().unwrap().as_str()),
                GoType::new("P"),
            ],
        );
        let beta_case = apply_go_type(
            helper.public_case.as_str(),
            &[
                GoType::new(beta.row_name().unwrap().as_str()),
                GoType::new("P"),
            ],
        );
        assert_ne!(alpha_case, beta_case);
    }

    #[test]
    fn wide_sum_source_is_linear_in_arm_count() {
        fn render(arity: u64) -> (GoFacadeShell, String) {
            let shell = GoFacadeShell::new(&positional_shell(FacadeKind::Sum, arity)).unwrap();
            let mut declaration = String::new();
            for helper in shell
                .sum_keys
                .iter()
                .map(|helper| (helper.key.clone(), helper.clone()))
                .collect::<BTreeMap<_, _>>()
                .values()
            {
                helper.render_declaration(&mut declaration);
            }
            shell.render_declaration(&mut declaration).unwrap();
            (shell, declaration)
        }

        let (_, reference) = render(257);
        let (shell, declaration) = render(513);
        let row = shell.row_name().unwrap();

        assert_eq!(declaration.matches("func NewSumCase").count(), 513);
        assert!(declaration.matches(shell.name().as_str()).count() <= 8);
        assert!(declaration.matches(row.as_str()).count() <= 16);
        assert!(declaration.len() > reference.len());
        assert!(declaration.len() <= reference.len() * 3);
        assert!(declaration.len() < 1_000_000);
    }

    #[test]
    fn ordinary_product_and_sum_claims_match_rendered_declarations() {
        let product = GoFacadeShell::new(&positional_shell(FacadeKind::Product, 2)).unwrap();
        let sum = GoFacadeShell::new(&positional_shell(FacadeKind::Sum, 2)).unwrap();
        let shells = BTreeMap::from([
            (product.id().clone(), product.clone()),
            (sum.id().clone(), sum.clone()),
        ]);
        let sum_keys = sum
            .sum_keys
            .iter()
            .map(|helper| (helper.key.clone(), helper.clone()))
            .collect::<BTreeMap<_, _>>();
        let claims =
            build_facade_claims(&BTreeMap::new(), &shells, &sum_keys, &BTreeMap::new()).unwrap();

        for name in ["Unit", "Product", "Sum", "KioSum"] {
            assert!(
                claims
                    .owner(
                        &GoFacadeScope::Package,
                        &go_identifier(name.to_owned()).unwrap(),
                    )
                    .is_some()
            );
        }
        assert_eq!(sum.row_name().unwrap().as_str(), "SumRow");
        for (n, helper) in sum_keys.values().enumerate() {
            assert_eq!(helper.public_case.as_str(), format!("SumCase{}", n + 1));
            assert_eq!(helper.constructor.as_str(), format!("NewSumCase{}", n + 1));
        }
    }

    #[test]
    fn unreachable_product_and_sum_are_not_phantom_claims() {
        let claims = build_facade_claims(
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        )
        .unwrap();
        for name in ["Product", "Sum"] {
            assert!(
                claims
                    .owner(
                        &GoFacadeScope::Package,
                        &go_identifier(name.to_owned()).unwrap(),
                    )
                    .is_none()
            );
        }
        for name in ["Unit", "KioSum"] {
            assert!(
                claims
                    .owner(
                        &GoFacadeScope::Package,
                        &go_identifier(name.to_owned()).unwrap(),
                    )
                    .is_some()
            );
        }
    }

    #[test]
    fn exact_alias_owner_rejects_same_spelling_for_another_sum_context() {
        let alias = go_identifier("Env_Api_value_ret".to_owned()).unwrap();
        let row_a = go_identifier("kioSumUse_M1_C3_apiH_N1_a_U0".to_owned()).unwrap();
        let row_b = go_identifier("kioSumUse_M1_C3_apiH_N1_b_U0".to_owned()).unwrap();
        let collision = ScopeClaims::try_collect([
            (
                GoFacadeScope::Package,
                alias.clone(),
                GoSumAliasNameOwner::Alias {
                    row: row_a,
                    alias: alias.clone(),
                },
            ),
            (
                GoFacadeScope::Package,
                alias.clone(),
                GoSumAliasNameOwner::Alias { row: row_b, alias },
            ),
        ]);
        assert!(collision.is_err());
    }

    #[test]
    fn contextual_row_site_frame_preserves_module_and_owner_boundaries() {
        let host = |module: &[&str], name: &str| {
            BoundaryFacadeSiteId::new(
                module.iter().map(|segment| (*segment).to_owned()).collect(),
                BoundaryFacadeSiteOwner::HostFunction {
                    name: name.to_owned(),
                },
            )
            .unwrap()
        };
        let export = BoundaryFacadeSiteId::new(
            vec!["a_b".to_owned()],
            BoundaryFacadeSiteOwner::ExportedFunction {
                name: "call".to_owned(),
            },
        )
        .unwrap();
        assert_ne!(
            encode_site_frame(&host(&["a_b"], "call")),
            encode_site_frame(&host(&["a", "b"], "call"))
        );
        assert_ne!(
            encode_site_frame(&host(&["a_b"], "call")),
            encode_site_frame(&export)
        );
    }

    #[test]
    fn recursion_ancestry_is_not_part_of_context_identity() {
        let context = GoFacadeContext::erased(GoErasureReason::UnboundType);
        let first_walk = vec![qualified(&["api"], "Outer")];
        let second_walk = vec![qualified(&["api"], "Other"), qualified(&["api"], "Outer")];
        assert_ne!(first_walk, second_walk);
        assert_eq!(context, context.clone());
        assert_eq!(BTreeSet::from([context]).len(), 1);
    }
}

/// Semantic declaration-owned heads and the exact cursor after their cut.
///
/// This projection is available for both live and retained sites. Its cursors
/// support type/name realization only; no execution fact is present.
pub(crate) struct GoCallableEntry<'site, 'source> {
    stages: Vec<GoCallableHeadStage<'site, 'source>>,
    returned: GoFacadeUseRef<'site, 'source>,
}

impl<'site, 'source> GoCallableEntry<'site, 'source> {
    pub(crate) fn stages(&self) -> &[GoCallableHeadStage<'site, 'source>] {
        &self.stages
    }

    pub(crate) fn returned(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.returned
    }
}

/// One semantic declaration-owned head with no execution capability.
pub(crate) enum GoCallableHeadStage<'site, 'source> {
    Type(GoCallableTypeHeadStage<'source>),
    Value(GoCallableValueHeadStage<'site, 'source>),
}

impl<'site, 'source> GoCallableHeadStage<'site, 'source> {
    pub(crate) fn type_stage(&self) -> Option<&GoCallableTypeHeadStage<'source>> {
        match self {
            Self::Type(stage) => Some(stage),
            Self::Value(_) => None,
        }
    }

    pub(crate) fn value_stage(&self) -> Option<&GoCallableValueHeadStage<'site, 'source>> {
        match self {
            Self::Value(stage) => Some(stage),
            Self::Type(_) => None,
        }
    }
}

/// Semantic metadata for one declaration-owned type head.
pub(crate) struct GoCallableTypeHeadStage<'source> {
    id: FacadeBinderId,
    binder: &'source FacadeBinder,
}

impl<'source> GoCallableTypeHeadStage<'source> {
    pub(crate) fn id(&self) -> FacadeBinderId {
        self.id
    }

    pub(crate) fn binder(&self) -> &'source FacadeBinder {
        self.binder
    }

    pub(crate) fn index_constraint(&self) -> String {
        format!("KioIndexKind_{}", index::kind_key(&self.binder.kind))
    }
}

/// Contextual facade slots for one declaration-owned value head.
pub(crate) struct GoCallableValueHeadStage<'site, 'source> {
    slots: Vec<GoFacadeUseRef<'site, 'source>>,
    layout: &'source CallableValueStageLayout,
}

impl<'site, 'source> GoCallableValueHeadStage<'site, 'source> {
    pub(crate) fn slots(&self) -> &[GoFacadeUseRef<'site, 'source>] {
        &self.slots
    }

    pub(crate) fn public_parameters(
        &self,
    ) -> Result<Vec<GoPublicParameter<'site, 'source>>, GoFacadeError> {
        public_parameters(&self.slots, self.layout)
    }
}

/// Exact live classification of one public newtype member.
///
/// The opaque payloads can be minted only after the member identity, its
/// site-local nominal declaration, every declaration head, and the relevant
/// live post-cut topology agree. In particular, a projector whose ordinary
/// payload happens to have a Church/CPS shape cannot manufacture the
/// existential variant.
pub(crate) enum GoLiveNewtypeMemberEntry<'site, 'source> {
    Constructor(GoLiveNewtypeConstructorEntry<'site, 'source>),
    Projector(GoLiveNewtypeProjectorEntry<'site, 'source>),
    ExistentialProjector(GoLiveExistentialProjectorEntry<'site, 'source>),
}

impl<'site, 'source> GoLiveNewtypeMemberEntry<'site, 'source> {
    /// The one paired declaration-head entry owned by this capability.
    pub(crate) fn entry(&self) -> &GoLiveCallableEntry<'site, 'source> {
        match self {
            Self::Constructor(member) => member.entry(),
            Self::Projector(member) => member.entry(),
            Self::ExistentialProjector(member) => member.entry(),
        }
    }

    /// Exact source-grouped public value parameters for the member method.
    ///
    /// Declaration type heads remain execution-only nullary stages. An
    /// existential projector appends its validated continuation cursor to
    /// the declaration-owned receiver slots, making the public method the
    /// established `(receiver, continuation) -> R` shape rather than a
    /// method returning the intermediate CPS function.
    pub(crate) fn public_parameters(
        &self,
    ) -> Result<Vec<GoPublicParameter<'site, 'source>>, GoFacadeError> {
        let mut parameters = self
            .entry()
            .stages()
            .iter()
            .find_map(GoLiveHeadStage::value_stage)
            .expect("a validated newtype member owns one value head")
            .public_parameters()?;
        if let Self::ExistentialProjector(member) = self {
            parameters.push(GoPublicParameter::Value(
                member.continuation().semantic().clone(),
            ));
        }
        Ok(parameters)
    }

    /// Exact public result cursor after member-specific flattening.
    pub(crate) fn result(&self) -> &GoLiveFacadeUseRef<'site, 'source> {
        match self {
            Self::Constructor(member) => member.entry().returned(),
            Self::Projector(member) => member.entry().returned(),
            Self::ExistentialProjector(member) => member.selected_result(),
        }
    }
}

/// Opaque proof that a live site is one validated constructor.
pub(crate) struct GoLiveNewtypeConstructorEntry<'site, 'source> {
    entry: GoLiveCallableEntry<'site, 'source>,
}

impl<'site, 'source> GoLiveNewtypeConstructorEntry<'site, 'source> {
    pub(crate) fn entry(&self) -> &GoLiveCallableEntry<'site, 'source> {
        &self.entry
    }
}

/// Opaque proof that a live site is one non-existential projector.
pub(crate) struct GoLiveNewtypeProjectorEntry<'site, 'source> {
    entry: GoLiveCallableEntry<'site, 'source>,
}

impl<'site, 'source> GoLiveNewtypeProjectorEntry<'site, 'source> {
    pub(crate) fn entry(&self) -> &GoLiveCallableEntry<'site, 'source> {
        &self.entry
    }
}

/// Opaque proof of an existential projector and its flattened public cut.
pub(crate) struct GoLiveExistentialProjectorEntry<'site, 'source> {
    entry: GoLiveCallableEntry<'site, 'source>,
    continuation: GoLiveFacadeUseRef<'site, 'source>,
    selected_result: GoLiveFacadeUseRef<'site, 'source>,
}

impl<'site, 'source> GoLiveExistentialProjectorEntry<'site, 'source> {
    pub(crate) fn entry(&self) -> &GoLiveCallableEntry<'site, 'source> {
        &self.entry
    }

    pub(crate) fn continuation(&self) -> &GoLiveFacadeUseRef<'site, 'source> {
        &self.continuation
    }

    pub(crate) fn selected_result(&self) -> &GoLiveFacadeUseRef<'site, 'source> {
        &self.selected_result
    }
}

/// Live-only callable view. Retained sites cannot construct this type.
#[derive(Clone, Copy)]
pub(crate) struct GoLiveFacadeSite<'site, 'source> {
    site: &'site GoFacadeSite<'source>,
    execution: &'source CallableExecutionLayout,
}

impl<'site, 'source> GoLiveFacadeSite<'site, 'source> {
    pub(crate) fn site(&self) -> &'site GoFacadeSite<'source> {
        self.site
    }

    fn uses(&self) -> GoLiveUseContext<'site, 'source> {
        GoLiveUseContext { site: self.site }
    }

    /// Pair the declaration-owned semantic cut with its exact execution cut.
    /// The returned cursor begins after every paired head, so those actions
    /// cannot also be consumed through generic per-use traversal.
    pub(crate) fn callable_entry(
        &self,
    ) -> Result<GoLiveCallableEntry<'site, 'source>, GoFacadeError> {
        self.callable_entry_with_indices(false)
    }

    pub(crate) fn selected_callable_entry(
        &self,
    ) -> Result<GoLiveCallableEntry<'site, 'source>, GoFacadeError> {
        self.callable_entry_with_indices(true)
    }

    pub(crate) fn native_callable_entry(
        &self,
    ) -> Result<GoLiveCallableEntry<'site, 'source>, GoFacadeError> {
        self.callable_entry_with_selection(true, true)
    }

    fn callable_entry_with_indices(
        &self,
        selected: bool,
    ) -> Result<GoLiveCallableEntry<'site, 'source>, GoFacadeError> {
        self.callable_entry_with_selection(selected, false)
    }

    fn callable_entry_with_selection(
        &self,
        selected: bool,
        native: bool,
    ) -> Result<GoLiveCallableEntry<'site, 'source>, GoFacadeError> {
        let semantic = self.site.callable_entry_with_selection(selected, native)?;
        let execution = self.execution.head_stages();
        if semantic.stages.len() != execution.len() {
            return Err(GoFacadeError::new(
                "live semantic and execution callable heads have different lengths",
            ));
        }

        let mut stages = Vec::with_capacity(execution.len());
        for (semantic_stage, execution_stage) in semantic.stages.iter().zip(execution) {
            match execution_stage {
                CallableExecutionStage::Type { action } => {
                    let Some(semantic) = semantic_stage.type_stage() else {
                        return Err(GoFacadeError::new(
                            "live semantic and execution callable head kinds differ",
                        ));
                    };
                    stages.push(GoLiveHeadStage::Type(GoLiveTypeHeadStage {
                        id: semantic.id(),
                        binder: semantic.binder(),
                        action: *action,
                    }));
                }
                CallableExecutionStage::Value(layout) => {
                    let Some(semantic) = semantic_stage.value_stage() else {
                        return Err(GoFacadeError::new(
                            "live semantic and execution callable head kinds differ",
                        ));
                    };
                    stages.push(GoLiveHeadStage::Value(GoLiveValueHeadStage {
                        slots: semantic
                            .slots()
                            .iter()
                            .cloned()
                            .map(|slot| GoLiveFacadeUseRef::new(self.uses(), slot))
                            .collect(),
                        layout,
                    }));
                }
            }
        }
        Ok(GoLiveCallableEntry {
            stages,
            returned: GoLiveFacadeUseRef::new(self.uses(), semantic.returned),
        })
    }

    /// Classify and validate one live public newtype member from the exact
    /// owner-local nominal declaration paired with this site.
    ///
    /// Existentiality comes only from that declaration's existential binder
    /// inventory. The returned facade shape is then checked as evidence for
    /// the already-classified projector, never used to infer the class.
    pub(crate) fn newtype_member_entry(
        &self,
    ) -> Result<GoLiveNewtypeMemberEntry<'site, 'source>, GoFacadeError> {
        self.newtype_member_entry_with_indices(false)
    }

    pub(crate) fn selected_newtype_member_entry(
        &self,
    ) -> Result<GoLiveNewtypeMemberEntry<'site, 'source>, GoFacadeError> {
        self.newtype_member_entry_with_indices(true)
    }

    fn newtype_member_entry_with_indices(
        &self,
        selected: bool,
    ) -> Result<GoLiveNewtypeMemberEntry<'site, 'source>, GoFacadeError> {
        let (newtype, member, role) = match self.site.id().owner() {
            BoundaryFacadeSiteOwner::NewtypeConstructor { newtype, member } => {
                (newtype, member, GoNewtypeMemberRole::Constructor)
            }
            BoundaryFacadeSiteOwner::NewtypeProjector { newtype, member } => {
                (newtype, member, GoNewtypeMemberRole::Projector)
            }
            BoundaryFacadeSiteOwner::HostFunction { .. }
            | BoundaryFacadeSiteOwner::ExportedFunction { .. } => {
                return Err(GoFacadeError::new(
                    "a non-newtype facade site cannot mint a newtype-member capability",
                ));
            }
        };
        let name =
            QualifiedTypeName::new(self.site.id().module_segments().to_vec(), newtype.clone())
                .ok_or_else(|| {
                    GoFacadeError::new("a newtype member has an invalid owner identity")
                })?;
        let declaration = self
            .site
            .prepared()
            .nominals()
            .declaration(&name)
            .ok_or_else(|| {
                GoFacadeError::new(format!(
                    "newtype member owner {}.{} is absent from its site-local nominal snapshot",
                    name.module_segments().join("."),
                    name.name()
                ))
            })?;
        let BoundaryNominalDeclaration::Newtype {
            type_params,
            existential_params,
            surface,
            ..
        } = declaration
        else {
            return Err(GoFacadeError::new(format!(
                "newtype member owner {}.{} resolves to a non-newtype nominal",
                name.module_segments().join("."),
                name.name()
            )));
        };
        let Some(realization) = self.site.nominals.get(&name) else {
            return Err(GoFacadeError::new(
                "newtype member owner is absent from its realized site-local nominal map",
            ));
        };
        if realization.arity() != type_params.len() {
            return Err(GoFacadeError::new(
                "newtype member owner and realized nominal disagree on universal arity",
            ));
        }
        if !newtype_surface_selects(surface, role, member) {
            return Err(GoFacadeError::new(format!(
                "newtype member {}.{}.{} disagrees with its site-local public surface",
                name.module_segments().join("."),
                name.name(),
                member
            )));
        }

        let mut expected_type_heads = type_params.iter().collect::<Vec<_>>();
        if role == GoNewtypeMemberRole::Constructor {
            expected_type_heads.extend(existential_params);
        }
        let entry = self.callable_entry_with_indices(selected)?;
        validate_newtype_member_heads(&entry, &expected_type_heads)?;

        match role {
            GoNewtypeMemberRole::Constructor => Ok(GoLiveNewtypeMemberEntry::Constructor(
                GoLiveNewtypeConstructorEntry { entry },
            )),
            GoNewtypeMemberRole::Projector if existential_params.is_empty() => Ok(
                GoLiveNewtypeMemberEntry::Projector(GoLiveNewtypeProjectorEntry { entry }),
            ),
            GoNewtypeMemberRole::Projector => {
                let (continuation, selected_result) =
                    self.validate_existential_projector_cut(&entry, existential_params)?;
                Ok(GoLiveNewtypeMemberEntry::ExistentialProjector(
                    GoLiveExistentialProjectorEntry {
                        entry,
                        continuation,
                        selected_result,
                    },
                ))
            }
        }
    }

    fn validate_existential_projector_cut(
        &self,
        entry: &GoLiveCallableEntry<'site, 'source>,
        existential_params: &[BoundaryNominalTypeParam],
    ) -> Result<
        (
            GoLiveFacadeUseRef<'site, 'source>,
            GoLiveFacadeUseRef<'site, 'source>,
        ),
        GoFacadeError,
    > {
        let (selected_binder, cps_function) = match entry.returned().view()? {
            GoLiveFacadeUseView::Forall { semantic, result } => {
                if semantic.binder_metadata().kind != crate::ast::Kind::Star {
                    return Err(GoFacadeError::new(
                        "existential projector selected-result binder is not kind-*",
                    ));
                }
                (semantic.binder(), result)
            }
            _ => {
                return Err(GoFacadeError::new(
                    "existential projector post-cut return is not exactly an outer Forall",
                ));
            }
        };

        let (continuation, selected_result) = match cps_function.view()? {
            GoLiveFacadeUseView::Function {
                layout,
                slots,
                result,
                ..
            } => {
                validate_single_source_function_layout(
                    layout,
                    slots.len(),
                    "existential projector outer CPS function",
                )?;
                let [continuation] = slots.as_slice() else {
                    return Err(GoFacadeError::new(
                        "existential projector outer CPS function does not have one continuation slot",
                    ));
                };
                (continuation.clone(), result)
            }
            _ => {
                return Err(GoFacadeError::new(
                    "existential projector outer Forall does not return one CPS function",
                ));
            }
        };
        self.require_selected_result(&selected_result, selected_binder)?;

        let mut payload_function = continuation.clone();
        for (index, expected) in existential_params.iter().enumerate() {
            payload_function = match payload_function.view()? {
                GoLiveFacadeUseView::Forall { semantic, result }
                    if semantic.binder_metadata().name == expected.name()
                        && &semantic.binder_metadata().kind == expected.kind() =>
                {
                    result
                }
                GoLiveFacadeUseView::Forall { .. } => {
                    return Err(GoFacadeError::new(format!(
                        "existential projector continuation binder {index} disagrees with its site-local nominal declaration"
                    )));
                }
                _ => {
                    return Err(GoFacadeError::new(format!(
                        "existential projector continuation is missing existential Forall {index}"
                    )));
                }
            };
        }

        let payload_result = match payload_function.view()? {
            GoLiveFacadeUseView::Function {
                layout,
                slots,
                result,
                ..
            } => {
                validate_existential_payload_function_layout(
                    layout,
                    slots.len(),
                    "existential projector continuation payload function",
                )?;
                result
            }
            _ => {
                return Err(GoFacadeError::new(
                    "existential projector continuation does not end in exactly one payload function",
                ));
            }
        };
        self.require_selected_result(&payload_result, selected_binder)?;

        Ok((continuation, selected_result))
    }

    fn require_selected_result(
        &self,
        cursor: &GoLiveFacadeUseRef<'site, 'source>,
        selected_binder: FacadeBinderId,
    ) -> Result<(), GoFacadeError> {
        let Some(source) = cursor.semantic.source() else {
            return Err(GoFacadeError::new(
                "existential projector selected result has no semantic source",
            ));
        };
        if source.arena() != &GoFacadeArenaId::Root {
            return Err(GoFacadeError::new(
                "existential projector selected result escaped its root facade arena",
            ));
        }
        if !matches!(
            self.site.use_at(&cursor.semantic.traversal.context)?,
            FacadeUse::Bound { binder, .. } if *binder == selected_binder
        ) {
            return Err(GoFacadeError::new(
                "existential projector CPS result is not bound by its selected-result Forall",
            ));
        }
        if !matches!(
            cursor.view()?,
            GoLiveFacadeUseView::Erased {
                reason: GoErasureReason::UnboundType,
                ..
            }
        ) {
            return Err(GoFacadeError::new(
                "existential projector selected-result cursor does not retain its live bound view",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GoNewtypeMemberRole {
    Constructor,
    Projector,
}

fn newtype_surface_selects(
    surface: &BoundaryNewtypeSurface,
    role: GoNewtypeMemberRole,
    member: &str,
) -> bool {
    match (role, surface) {
        (
            GoNewtypeMemberRole::Constructor,
            BoundaryNewtypeSurface::Constructor { member: actual },
        )
        | (
            GoNewtypeMemberRole::Constructor,
            BoundaryNewtypeSurface::Both {
                constructor: actual,
                ..
            },
        )
        | (GoNewtypeMemberRole::Projector, BoundaryNewtypeSurface::Projector { member: actual })
        | (
            GoNewtypeMemberRole::Projector,
            BoundaryNewtypeSurface::Both {
                projector: actual, ..
            },
        ) => actual == member,
        _ => false,
    }
}

fn validate_newtype_member_heads(
    entry: &GoLiveCallableEntry<'_, '_>,
    expected_type_heads: &[&BoundaryNominalTypeParam],
) -> Result<(), GoFacadeError> {
    if entry.stages().len() != expected_type_heads.len() + 1 {
        return Err(GoFacadeError::new(
            "newtype member declaration-head count disagrees with its site-local nominal declaration",
        ));
    }
    for (index, (stage, expected)) in entry.stages().iter().zip(expected_type_heads).enumerate() {
        let Some(stage) = stage.type_stage() else {
            return Err(GoFacadeError::new(format!(
                "newtype member declaration head {index} is not type-valued"
            )));
        };
        if stage.binder().name != expected.name() || &stage.binder().kind != expected.kind() {
            return Err(GoFacadeError::new(format!(
                "newtype member declaration type head {index} disagrees with its owner binder"
            )));
        }
        stage.require_invoke_nullary();
    }

    let Some(value_stage) = entry.stages().last().and_then(GoLiveHeadStage::value_stage) else {
        return Err(GoFacadeError::new(
            "newtype member declaration does not end in one value head",
        ));
    };
    if value_stage.source_groups()?.len() != 1 {
        return Err(GoFacadeError::new(
            "newtype member declaration value head does not own exactly one source parameter",
        ));
    }
    Ok(())
}

fn validate_single_source_function_layout(
    layout: &CallableValueStageLayout,
    facade_slot_count: usize,
    context: &str,
) -> Result<(), GoFacadeError> {
    if layout.source_param_count() != 1
        || layout.body_abi_arity() != 1
        || layout.facade_slot_count() != facade_slot_count
        || layout.source_params().len() != 1
    {
        return Err(GoFacadeError::new(format!(
            "{context} does not retain one exact source parameter"
        )));
    }
    let source = &layout.source_params()[0];
    let expected_adapter = match facade_slot_count {
        0 => CallableSourceParamAdapter::UnitValue,
        1 => CallableSourceParamAdapter::Identity,
        _ => CallableSourceParamAdapter::RightNest,
    };
    if source.facade_slots() != (0..facade_slot_count) || source.adapter() != expected_adapter {
        return Err(GoFacadeError::new(format!(
            "{context} source adapter disagrees with its exact facade slots"
        )));
    }
    Ok(())
}

fn validate_existential_payload_function_layout(
    layout: &CallableValueStageLayout,
    facade_slot_count: usize,
    context: &str,
) -> Result<(), GoFacadeError> {
    if layout.source_param_count() == 0 {
        if layout.body_abi_arity() == 0
            && facade_slot_count == 0
            && layout.facade_slot_count() == 0
            && layout.source_params().is_empty()
        {
            return Ok(());
        }
        return Err(GoFacadeError::new(format!(
            "{context} nullary source layout disagrees with its exact facade slots"
        )));
    }
    validate_single_source_function_layout(layout, facade_slot_count, context)
}

/// One declaration-owned live head with semantic and execution facts paired.
pub(crate) enum GoLiveHeadStage<'site, 'source> {
    Type(GoLiveTypeHeadStage<'source>),
    Value(GoLiveValueHeadStage<'site, 'source>),
}

/// Opaque capability for one declaration-owned live type head.
///
/// Its private action cannot be detached and used to invoke a retained or
/// independently assembled stage. Holding this value proves that the action
/// came from the same live entry as its binder metadata.
pub(crate) struct GoLiveTypeHeadStage<'source> {
    id: FacadeBinderId,
    binder: &'source FacadeBinder,
    action: CallableTypeStageAction,
}

impl<'source> GoLiveTypeHeadStage<'source> {
    pub(crate) fn id(&self) -> FacadeBinderId {
        self.id
    }

    pub(crate) fn binder(&self) -> &'source FacadeBinder {
        self.binder
    }

    /// Validate the only execution operation this opaque capability admits.
    ///
    /// The exhaustive match deliberately makes a new action variant a
    /// compile-time design decision instead of silently widening invocation.
    pub(crate) fn require_invoke_nullary(&self) {
        match self.action {
            CallableTypeStageAction::InvokeNullary => {}
        }
    }
}

/// Opaque capability for one declaration-owned live value head.
///
/// Slots stay readable for public signature rendering. The ABI layout never
/// leaves the capability: callers can only ask for validated source groups
/// whose adapter is already bound to this head's exact slot slice.
pub(crate) struct GoLiveValueHeadStage<'site, 'source> {
    slots: Vec<GoLiveFacadeUseRef<'site, 'source>>,
    layout: &'source CallableValueStageLayout,
}

impl<'site, 'source> GoLiveValueHeadStage<'site, 'source> {
    pub(crate) fn slots(&self) -> &[GoLiveFacadeUseRef<'site, 'source>] {
        &self.slots
    }

    pub(crate) fn public_parameter_count(&self) -> usize {
        self.layout.public_parameter_count()
    }

    pub(crate) fn public_parameters(
        &self,
    ) -> Result<Vec<GoPublicParameter<'site, 'source>>, GoFacadeError> {
        let slots = self
            .slots
            .iter()
            .map(|slot| slot.semantic().clone())
            .collect::<Vec<_>>();
        public_parameters(&slots, self.layout)
    }

    pub(crate) fn source_groups(
        &self,
    ) -> Result<Vec<GoLiveValueSourceGroup<'_, 'site, 'source>>, GoFacadeError> {
        if self.layout.facade_slot_count() != self.slots.len()
            || self.layout.source_param_count() != self.layout.body_abi_arity()
            || self.layout.source_params().len() != self.layout.body_abi_arity()
        {
            return Err(GoFacadeError::new(
                "live value-head layout disagrees with its paired slot inventory",
            ));
        }

        self.layout
            .source_params()
            .iter()
            .enumerate()
            .map(|(index, source)| {
                let range = source.facade_slots();
                let slots = self.slots.get(range).ok_or_else(|| {
                    GoFacadeError::new(format!(
                        "live value-head source group {index} is outside its paired slots"
                    ))
                })?;
                let kind = match source.adapter() {
                    CallableSourceParamAdapter::UnitValue if slots.is_empty() => {
                        GoLiveValueSourceGroupKind::UnitValue
                    }
                    CallableSourceParamAdapter::Identity if slots.len() == 1 => {
                        GoLiveValueSourceGroupKind::Identity(&slots[0])
                    }
                    CallableSourceParamAdapter::RightNest if slots.len() > 1 => {
                        GoLiveValueSourceGroupKind::RightNest(slots)
                    }
                    _ => {
                        return Err(GoFacadeError::new(format!(
                            "live value-head source group {index} disagrees with its adapter"
                        )));
                    }
                };
                Ok(GoLiveValueSourceGroup { kind })
            })
            .collect()
    }
}

/// One source parameter with its adapter inseparably bound to exact live
/// facade slots.
pub(crate) struct GoLiveValueSourceGroup<'head, 'site, 'source> {
    kind: GoLiveValueSourceGroupKind<'head, 'site, 'source>,
}

enum GoLiveValueSourceGroupKind<'head, 'site, 'source> {
    UnitValue,
    Identity(&'head GoLiveFacadeUseRef<'site, 'source>),
    RightNest(&'head [GoLiveFacadeUseRef<'site, 'source>]),
}

/// Validated topology of one opaque value-head source group.
pub(crate) enum GoLiveValueSourceGroupView<'head, 'site, 'source> {
    UnitValue,
    Identity(&'head GoLiveFacadeUseRef<'site, 'source>),
    RightNest(&'head [GoLiveFacadeUseRef<'site, 'source>]),
}

impl<'head, 'site, 'source> GoLiveValueSourceGroup<'head, 'site, 'source> {
    pub(crate) fn view(&self) -> GoLiveValueSourceGroupView<'_, 'site, 'source> {
        match &self.kind {
            GoLiveValueSourceGroupKind::UnitValue => GoLiveValueSourceGroupView::UnitValue,
            GoLiveValueSourceGroupKind::Identity(slot) => {
                GoLiveValueSourceGroupView::Identity(slot)
            }
            GoLiveValueSourceGroupKind::RightNest(slots) => {
                GoLiveValueSourceGroupView::RightNest(slots)
            }
        }
    }
}

/// Paired callable heads and the exact cursor after their cut.
pub(crate) struct GoLiveCallableEntry<'site, 'source> {
    stages: Vec<GoLiveHeadStage<'site, 'source>>,
    returned: GoLiveFacadeUseRef<'site, 'source>,
}

impl<'site, 'source> GoLiveCallableEntry<'site, 'source> {
    pub(crate) fn stages(&self) -> &[GoLiveHeadStage<'site, 'source>] {
        &self.stages
    }

    pub(crate) fn returned(&self) -> &GoLiveFacadeUseRef<'site, 'source> {
        &self.returned
    }
}

impl<'site, 'source> GoLiveHeadStage<'site, 'source> {
    pub(crate) fn type_stage(&self) -> Option<&GoLiveTypeHeadStage<'source>> {
        match self {
            Self::Type(stage) => Some(stage),
            Self::Value(_) => None,
        }
    }

    pub(crate) fn value_stage(&self) -> Option<&GoLiveValueHeadStage<'site, 'source>> {
        match self {
            Self::Value(stage) => Some(stage),
            Self::Type(_) => None,
        }
    }
}

/// Complete pure Go facade realization over one prepared boundary catalog.
///
/// The catalog borrows the preparation transaction. A [`GoFacadeSite`]
/// retains the exact [`PreparedBoundaryCallableSite`] from that transaction,
/// so live execution and semantic arenas cannot be independently rejoined.
/// The outer package compositor owns the prepared transaction and this
/// borrowing catalog as adjacent values; the catalog deliberately does not
/// attempt unsafe or self-referential ownership.
pub(crate) struct GoFacadeCatalog<'a> {
    prepared: &'a PreparedBoundaryCallableSites,
    semantic_nominals: BTreeSet<QualifiedTypeName>,
    host_bindings: GoHostBindingPlan,
    sites: BTreeMap<BoundaryFacadeSiteId, GoFacadeSite<'a>>,
    shells: BTreeMap<FacadeShellId, GoFacadeShell>,
    sum_keys: BTreeMap<SemanticKey, GoSumKey>,
    carriers: BTreeMap<QualifiedTypeName, GoNewtypeCarrier>,
    shell_provenance: BTreeMap<FacadeShellId, GoDeclarationProvenance>,
    sum_key_provenance: BTreeMap<SemanticKey, GoDeclarationProvenance>,
    carrier_provenance: BTreeMap<QualifiedTypeName, GoDeclarationProvenance>,
    indices: GoIndexDeclarations,
    claims: GoFacadeClaims,
}

impl<'a> GoFacadeCatalog<'a> {
    pub(super) fn root_parameter_names(
        prepared: &PreparedBoundaryCallableSites,
        blocked: BTreeSet<String>,
    ) -> Vec<String> {
        host_parameter_names(prepared.host_bindings(), blocked)
    }

    pub(super) fn uses_root_parameter_names(&self, names: &[String]) -> bool {
        self.host_bindings
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .eq(names.iter().map(String::as_str))
    }

    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn prepare(
        prepared: &'a PreparedBoundaryCallableSites,
    ) -> Result<Self, GoFacadeError> {
        Self::prepare_with_host_names(
            prepared,
            &BTreeMap::new(),
            &super::history::HostMethods::default(),
            Self::root_parameter_names(prepared, BTreeSet::new()),
        )
    }

    pub(super) fn index_claims(
        prepared: &PreparedBoundaryCallableSites,
    ) -> impl Iterator<
        Item = (
            &QualifiedTypeName,
            crate::backends::public_names::PublicNameClaim,
        ),
    > {
        prepared
            .host_bindings()
            .map(|binding| binding.name())
            .chain(
                prepared
                    .public_newtypes()
                    .chain(prepared.retained_public_newtypes())
                    .map(|entry| entry.name()),
            )
            .map(|name| {
                (
                    name,
                    super::history::index_claim(&name.module_segments().join("/"), name.name()),
                )
            })
    }

    pub(super) fn shape_claims(&self) -> impl Iterator<Item = PublicNameClaim> + '_ {
        shape_claims(self.shells.keys(), &self.indices)
    }

    pub(super) fn shape_indices(&self) -> impl Iterator<Item = String> + '_ {
        self.indices
            .shapes
            .iter()
            .map(|id| self.host_bindings.shape_names.name(id, ShapeRole::Index))
    }

    pub(super) fn index_names(&self) -> &BTreeMap<QualifiedTypeName, String> {
        &self.host_bindings.index_names
    }

    pub(super) fn prepare_with_host_names(
        prepared: &'a PreparedBoundaryCallableSites,
        names: &BTreeMap<String, String>,
        host_methods: &super::history::HostMethods,
        parameter_names: Vec<String>,
    ) -> Result<Self, GoFacadeError> {
        let mut host_bindings = GoHostBindingPlan::prepare(
            prepared.host_bindings(),
            names,
            host_methods,
            parameter_names,
        )?;
        host_bindings.shape_names = ShapeNames::allocated(names);
        host_bindings.index_names = Arc::new(
            Self::index_claims(prepared)
                .filter_map(|(name, claim)| {
                    names
                        .get(&claim.id)
                        .map(|allocated| (name.clone(), allocated.clone()))
                })
                .collect(),
        );
        host_bindings.nominal_names = prepared
            .public_newtypes()
            .chain(prepared.retained_public_newtypes())
            .filter_map(|entry| {
                let name = entry.name();
                let claim = super::history::nominal_carrier_claim(
                    &name.module_segments().join("/"),
                    name.name(),
                );
                names
                    .get(&claim.id)
                    .map(|allocated| (name.clone(), allocated.clone()))
            })
            .collect();
        let mut sites = BTreeMap::new();
        let mut shell_provenance = BTreeMap::new();
        let mut sum_key_provenance = BTreeMap::new();
        let mut carrier_provenance = BTreeMap::new();
        for prepared_site in prepared.sites() {
            let site = GoFacadeSite::prepare(prepared_site, &host_bindings)?;
            if sites.insert(site.id().clone(), site).is_some() {
                return Err(GoFacadeError::new(
                    "one prepared Go facade site occurred more than once",
                ));
            }
        }

        let prepared_root_shells = prepared.shells().cloned().collect::<BTreeSet<_>>();
        let mut reachable = GoReachability::default();
        for binding in prepared.host_bindings() {
            host_bindings.preparation(binding, &mut reachable.indices)?;
        }
        for site in sites.values_mut() {
            let (mut site_reachable, carrier_parameters) = site.collect_reachability()?;
            site.carrier_parameters = carrier_parameters;
            if site.live().is_some()
                && matches!(
                    site.id().owner(),
                    BoundaryFacadeSiteOwner::ExportedFunction { .. }
                )
                && site
                    .callable_entry()?
                    .stages()
                    .iter()
                    .any(|stage| stage.type_stage().is_some())
            {
                let mut native_reachable = GoReachability::default();
                let entry = site.callable_entry_with_selection(true, true)?;
                site.collect_entry_reachability(&entry, &mut native_reachable)?;
                site.local_sum_rows = std::mem::take(&mut native_reachable.contextual_sums);
                site_reachable.merge(native_reachable)?;
            }
            let provenance = site.provenance();
            for shell in &site_reachable.shells {
                record_declaration_provenance(&mut shell_provenance, shell, provenance);
                if shell.kind() == FacadeKind::Sum {
                    for key in shell.ordered_keys() {
                        record_declaration_provenance(&mut sum_key_provenance, key, provenance);
                    }
                }
            }
            for carrier in &site_reachable.carriers {
                record_declaration_provenance(&mut carrier_provenance, carrier.name(), provenance);
            }
            let contextual_sums = std::mem::take(&mut site_reachable.contextual_sums);
            site.install_contextual_sum_rows(contextual_sums, &host_bindings)?;
            reachable.merge(site_reachable)?;
        }

        // The prepared catalogs are authority inventories, not eager Go
        // reachability. In particular, ignored transparent arguments remain
        // absent from `reachable`. Validate only that the lazy walk selected
        // identities already owned by a root plan or a nominal payload.
        let payload_shells = sites
            .values()
            .flat_map(|site| site.nominals.values())
            .filter_map(|nominal| match nominal {
                GoNominalPlan::Transparent { payload, .. } => Some(payload),
                _ => None,
            })
            .flat_map(|payload| payload.shell_dependencies())
            .cloned()
            .collect::<BTreeSet<_>>();
        if let Some(unowned) = reachable.shells.iter().find(|shell| {
            !prepared_root_shells.contains(*shell) && !payload_shells.contains(*shell)
        }) {
            return Err(GoFacadeError::new(format!(
                "Go reachability selected an unprepared {:?} facade shell",
                unowned.kind()
            )));
        }

        // Public inventories, unlike the lazy Go walk, also name nominal
        // carriers that an ignored transparent argument can leave unvisited.
        for entry in prepared.public_newtypes() {
            if entry.surface().uses_nominal_carrier() {
                record_declaration_provenance(
                    &mut carrier_provenance,
                    entry.name(),
                    GoDeclarationProvenance::Live,
                );
                reachable.carriers.insert(GoNewtypeCarrier::with_parameters(
                    entry.name(),
                    entry.type_params(),
                    host_bindings
                        .nominal_names
                        .get(entry.name())
                        .map(String::as_str),
                )?);
                for parameter in entry.type_params() {
                    reachable.indices.kind(parameter.kind())?;
                }
            }
        }
        for entry in prepared.retained_public_newtypes() {
            if entry.surface().uses_nominal_carrier() {
                let removed_at_version = prepared
                    .retained_public_newtype_removed_at(entry.name())
                    .expect("a retained Go newtype carrier has removal provenance");
                record_declaration_provenance(
                    &mut carrier_provenance,
                    entry.name(),
                    GoDeclarationProvenance::Retained { removed_at_version },
                );
                reachable.carriers.insert(GoNewtypeCarrier::with_parameters(
                    entry.name(),
                    entry.type_params(),
                    host_bindings
                        .nominal_names
                        .get(entry.name())
                        .map(String::as_str),
                )?);
                for parameter in entry.type_params() {
                    reachable.indices.kind(parameter.kind())?;
                }
            }
        }

        let shells = reachable
            .shells
            .iter()
            .map(|id| {
                Ok((
                    id.clone(),
                    GoFacadeShell::named(id, &host_bindings.shape_names)?,
                ))
            })
            .collect::<Result<BTreeMap<_, _>, GoFacadeError>>()?;
        let mut sum_keys = BTreeMap::new();
        for shell in shells.values() {
            for key in &shell.sum_keys {
                sum_keys
                    .entry(key.key.clone())
                    .or_insert_with(|| key.clone());
            }
        }
        let carriers = reachable
            .carriers
            .into_iter()
            .map(|carrier| (carrier.name().clone(), carrier))
            .collect::<BTreeMap<_, _>>();
        let mut claims = build_facade_claims(&sites, &shells, &sum_keys, &carriers)?;
        let index_claims = reachable.indices.claims().map(|(name, identity)| {
            (
                GoFacadeScope::Package,
                name.clone(),
                GoFacadeNameOwner::Index {
                    identity: identity.to_owned(),
                },
            )
        });
        claims = ScopeClaims::try_collect(
            claims
                .iter()
                .map(|(scope, name, owner)| (scope.clone(), name.clone(), owner.clone()))
                .chain(index_claims),
        )
        .map_err(|_| {
            GoFacadeError::new("static index declarations collide with facade declarations")
        })?;

        Ok(Self {
            prepared,
            semantic_nominals: prepared
                .public_newtypes()
                .map(|entry| entry.name().clone())
                .collect(),
            host_bindings,
            sites,
            shells,
            sum_keys,
            carriers,
            shell_provenance,
            sum_key_provenance,
            carrier_provenance,
            indices: reachable.indices,
            claims,
        })
    }

    /// Merge body conversion requirements before validating package-level names.
    pub(crate) fn finish_body_dependencies(
        &mut self,
        requirements: GoBodyRequirements,
    ) -> Result<(), GoFacadeError> {
        let reachable = requirements.0;
        self.indices.merge(reachable.indices)?;
        for id in reachable.shells {
            record_declaration_provenance(
                &mut self.shell_provenance,
                &id,
                GoDeclarationProvenance::Live,
            );
            let shell = GoFacadeShell::named(&id, &self.host_bindings.shape_names)?;
            for key in &shell.sum_keys {
                record_declaration_provenance(
                    &mut self.sum_key_provenance,
                    &key.key,
                    GoDeclarationProvenance::Live,
                );
                self.sum_keys
                    .entry(key.key.clone())
                    .or_insert_with(|| key.clone());
            }
            self.shells.entry(id).or_insert(shell);
        }
        for carrier in reachable.carriers {
            record_declaration_provenance(
                &mut self.carrier_provenance,
                carrier.name(),
                GoDeclarationProvenance::Live,
            );
            self.carriers
                .entry(carrier.name().clone())
                .or_insert(carrier);
        }
        let claims =
            build_facade_claims(&self.sites, &self.shells, &self.sum_keys, &self.carriers)?;
        let index_claims = self.indices.claims().map(|(name, identity)| {
            (
                GoFacadeScope::Package,
                name.clone(),
                GoFacadeNameOwner::Index {
                    identity: identity.to_owned(),
                },
            )
        });
        self.claims = ScopeClaims::try_collect(
            claims
                .iter()
                .map(|(scope, name, owner)| (scope.clone(), name.clone(), owner.clone()))
                .chain(index_claims),
        )
        .map_err(|_| {
            GoFacadeError::new("static index declarations collide with facade declarations")
        })?;
        Ok(())
    }

    pub(crate) fn site(&self, id: &BoundaryFacadeSiteId) -> Option<&GoFacadeSite<'a>> {
        self.sites.get(id)
    }

    pub(super) fn host_bindings(&self) -> &GoHostBindingPlan {
        &self.host_bindings
    }

    pub(crate) fn body_site<'body>(
        &'body self,
        body: &'body PreparedBodyFacade,
    ) -> Result<GoFacadeSite<'body>, GoFacadeError>
    where
        'a: 'body,
    {
        GoFacadeSite::prepare_body(&self.host_bindings, body)
    }

    pub(crate) fn prepared_sites(&self) -> &PreparedBoundaryCallableSites {
        self.prepared
    }

    pub(crate) fn semantic_nominals(&self) -> &BTreeSet<QualifiedTypeName> {
        &self.semantic_nominals
    }

    pub(crate) fn host_binding_declaration(&self) -> String {
        self.host_bindings.declaration()
    }

    pub(crate) fn host_binding_arguments(&self) -> String {
        self.host_bindings.arguments()
    }

    pub(crate) fn role_adapters(&self) -> impl ExactSizeIterator<Item = &GoRoleAdapter> {
        self.host_bindings.role_adapters()
    }

    pub(crate) fn host_preparations(&self) -> Result<Vec<GoHostPreparation<'_>>, GoFacadeError> {
        let mut indices = GoIndexDeclarations::default();
        self.prepared
            .host_bindings()
            .filter(|binding| matches!(binding.origin(), BoundaryHostBindingOrigin::Live))
            .map(|binding| self.host_bindings.preparation(binding, &mut indices))
            .collect()
    }

    pub(crate) fn parametric_host_carriers(
        &self,
    ) -> impl ExactSizeIterator<Item = &GoHostTypeCarrier> {
        self.host_bindings.parametric_carriers()
    }

    pub(crate) fn retained_host_types(&self) -> impl ExactSizeIterator<Item = &GoRetainedHostType> {
        self.host_bindings.retained_types()
    }

    pub(crate) fn sites(
        &self,
    ) -> impl DoubleEndedIterator<Item = &GoFacadeSite<'a>> + ExactSizeIterator {
        self.sites.values()
    }

    pub(crate) fn live_sites(&self) -> impl DoubleEndedIterator<Item = GoLiveFacadeSite<'_, 'a>> {
        self.sites.values().filter_map(GoFacadeSite::live)
    }

    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn shells(
        &self,
    ) -> impl DoubleEndedIterator<Item = &GoFacadeShell> + ExactSizeIterator {
        self.shells.values()
    }

    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn carriers(
        &self,
    ) -> impl DoubleEndedIterator<Item = &GoNewtypeCarrier> + ExactSizeIterator {
        self.carriers.values()
    }

    /// Live bridged public-newtype inventory. Retained nominal closures never
    /// enter this iterator and therefore cannot create package handles or
    /// callable members.
    pub(crate) fn public_newtypes(
        &self,
    ) -> impl DoubleEndedIterator<Item = &BoundaryPublicNewtypeInventoryEntry> + ExactSizeIterator
    {
        self.prepared.public_newtypes()
    }

    /// Construct the body's nominal value using the same visibility decision
    /// as the public facade. Unexposed nominals retain a private envelope;
    /// their payload cannot become a structural public Value view.
    pub(crate) fn construct_nominal(&self, name: &QualifiedTypeName, payload: &str) -> String {
        if self.nominal_is_transparent(name) {
            payload.to_owned()
        } else if let Some(carrier) = self.carriers.get(name) {
            format!("{}{{value: {payload}}}", carrier.storage_type())
        } else {
            format!("kioSealedValue{{value: {payload}}}")
        }
    }

    pub(crate) fn project_nominal(
        &self,
        name: &QualifiedTypeName,
        receiver: &str,
        host: &str,
    ) -> String {
        if self.nominal_is_transparent(name) {
            receiver.to_owned()
        } else {
            format!("kioNominalPayload({host}, {receiver})")
        }
    }

    fn nominal_is_transparent(&self, name: &QualifiedTypeName) -> bool {
        self.prepared
            .public_newtype(name)
            .is_some_and(|entry| !entry.surface().uses_nominal_carrier())
    }

    pub(super) fn named_nominal_carriers(&self) -> impl Iterator<Item = &GoNewtypeCarrier> {
        self.prepared
            .public_newtypes()
            .chain(self.prepared.retained_public_newtypes())
            .filter_map(|entry| self.carriers.get(entry.name()))
    }

    pub(crate) fn claims(&self) -> &GoFacadeClaims {
        &self.claims
    }

    /// Render declarations after the package compositor has merged and
    /// validated the complete package claim inventory.
    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn render_declarations(&self) -> Result<String, GoFacadeError> {
        self.render_declarations_with_docs(|_| String::new(), |_| String::new())
    }

    pub(crate) fn render_declarations_with_docs(
        &self,
        host_doc: impl Fn(&BoundaryHostBinding) -> String,
        newtype_doc: impl Fn(&BoundaryPublicNewtypeInventoryEntry) -> String,
    ) -> Result<String, GoFacadeError> {
        let mut out = String::new();
        render_sum_support(&mut out);
        self.indices.render(&mut out);
        for retained in self.retained_host_types() {
            retained.render_declaration(&mut out);
        }
        for carrier in self.parametric_host_carriers() {
            if let Some(binding) = self.prepared.host_binding(carrier.name()) {
                out.push_str(&host_doc(binding));
            }
            carrier.render_declaration(&mut out);
        }
        for carrier in self.carriers.values() {
            if let Some(entry) = self.prepared.public_newtype(carrier.name()) {
                out.push_str(&newtype_doc(entry));
            }
            carrier.render_declaration_with_provenance(
                &mut out,
                self.carrier_provenance
                    .get(carrier.name())
                    .copied()
                    .unwrap_or(GoDeclarationProvenance::Live),
            );
        }
        for key in self.sum_keys.values() {
            key.render_declaration_with_provenance(
                &mut out,
                self.sum_key_provenance
                    .get(&key.key)
                    .copied()
                    .unwrap_or(GoDeclarationProvenance::Live),
            );
        }
        for shell in self.shells.values() {
            shell.render_declaration_with_provenance(
                &mut out,
                self.shell_provenance
                    .get(shell.id())
                    .copied()
                    .unwrap_or(GoDeclarationProvenance::Live),
            )?;
        }
        for site in self.sites.values() {
            let provenance = match site.prepared().origin() {
                crate::backends::boundary_facade::PreparedBoundaryCallableOriginRef::Live(_) => {
                    GoDeclarationProvenance::Live
                }
                crate::backends::boundary_facade::PreparedBoundaryCallableOriginRef::Retained(
                    metadata,
                ) => GoDeclarationProvenance::Retained {
                    removed_at_version: metadata.removed_at_version(),
                },
            };
            for row in site.contextual_sum_rows.values() {
                render_deprecation_comment(&mut out, provenance.removed_at_version());
                writeln!(
                    out,
                    "type {}{} = {}\n",
                    row.name, row.type_declaration, row.concrete_type
                )
                .expect("writing to String cannot fail");
            }
        }
        Ok(out)
    }
}

fn build_facade_claims(
    sites: &BTreeMap<BoundaryFacadeSiteId, GoFacadeSite<'_>>,
    shells: &BTreeMap<FacadeShellId, GoFacadeShell>,
    sum_keys: &BTreeMap<SemanticKey, GoSumKey>,
    carriers: &BTreeMap<QualifiedTypeName, GoNewtypeCarrier>,
) -> Result<GoFacadeClaims, GoFacadeError> {
    let mut claims = vec![
        (
            GoFacadeScope::Package,
            go_identifier(UNIT_TYPE.to_owned())?,
            GoFacadeNameOwner::Support(GoFacadeSupportName::Unit),
        ),
        (
            GoFacadeScope::Package,
            go_identifier(SUM_CARRIER_TYPE.to_owned())?,
            GoFacadeNameOwner::Support(GoFacadeSupportName::SumCarrier),
        ),
        (
            GoFacadeScope::Package,
            go_identifier(SUM_CASE_MARKER.to_owned())?,
            GoFacadeNameOwner::Support(GoFacadeSupportName::SumCaseMarker),
        ),
        (
            GoFacadeScope::Package,
            go_identifier(SUM_ROW_CONSTRAINT.to_owned())?,
            GoFacadeNameOwner::Support(GoFacadeSupportName::SumRowConstraint),
        ),
    ];

    for shell in shells.values() {
        if let Some(name) = shell.standalone_value_name() {
            claims.push((
                GoFacadeScope::Package,
                name.clone(),
                GoFacadeNameOwner::Shell {
                    shell: shell.id.clone(),
                    role: GoShellNameRole::Shell,
                },
            ));
        }
        match shell.id.kind() {
            FacadeKind::Product => {
                for (key, name) in shell.id.ordered_keys().iter().zip(&shell.fields) {
                    claims.push((
                        GoFacadeScope::ProductFields(shell.id.clone()),
                        name.clone(),
                        GoFacadeNameOwner::ProductField {
                            shell: shell.id.clone(),
                            key: key.clone(),
                        },
                    ));
                }
            }
            FacadeKind::Sum => {
                claims.push((
                    GoFacadeScope::Package,
                    shell.row_name.clone().expect("a sum shell has a row name"),
                    GoFacadeNameOwner::Shell {
                        shell: shell.id.clone(),
                        role: GoShellNameRole::SumRow,
                    },
                ));
            }
        }
    }

    for helper in sum_keys.values() {
        for (name, role) in [
            (&helper.slot_witness, GoSumKeyNameRole::SlotWitness),
            (&helper.row_constraint, GoSumKeyNameRole::RowConstraint),
            (&helper.public_case, GoSumKeyNameRole::PublicCase),
            (&helper.private_case, GoSumKeyNameRole::PrivateCase),
            (&helper.constructor, GoSumKeyNameRole::Constructor),
        ] {
            claims.push((
                GoFacadeScope::Package,
                name.clone(),
                GoFacadeNameOwner::SumKey {
                    key: helper.key.clone(),
                    role,
                },
            ));
        }
    }

    for carrier in carriers.values() {
        for (name, role) in [
            (&carrier.public_type, GoCarrierNameRole::PublicType),
            (&carrier.body_type, GoCarrierNameRole::BodyType),
        ] {
            claims.push((
                GoFacadeScope::Package,
                name.clone(),
                GoFacadeNameOwner::Carrier {
                    name: carrier.name.clone(),
                    role,
                },
            ));
        }
    }

    for site in sites.values() {
        for row in site.contextual_sum_rows.values() {
            claims.push((
                GoFacadeScope::Package,
                row.name.clone(),
                GoFacadeNameOwner::ContextualSumRow {
                    site: site.id().clone(),
                    ordinal: row.ordinal,
                },
            ));
        }
    }

    ScopeClaims::try_collect(claims).map_err(|collision| {
        GoFacadeError::new(format!(
            "Go facade namespace collision at {:?} name {} between {:?} and {:?}",
            collision.scope(),
            collision.name(),
            collision.first_owner(),
            collision.second_owner()
        ))
    })
}

fn render_sum_support(out: &mut String) {
    writeln!(out, "type {SUM_CASE_MARKER} interface {{").expect("writing to String cannot fail");
    writeln!(out, "\tkioCaseMarker()").expect("writing to String cannot fail");
    writeln!(out, "}}\n").expect("writing to String cannot fail");
    writeln!(out, "type {SUM_ROW_CONSTRAINT}[R any] interface {{")
        .expect("writing to String cannot fail");
    writeln!(out, "\tzeroCase(R) {SUM_CASE_MARKER}").expect("writing to String cannot fail");
    writeln!(out, "}}\n").expect("writing to String cannot fail");
    writeln!(
        out,
        "type {SUM_CARRIER_TYPE}[R {SUM_ROW_CONSTRAINT}[R]] struct {{"
    )
    .expect("writing to String cannot fail");
    writeln!(out, "\tphantom [0]*R").expect("writing to String cannot fail");
    writeln!(out, "\tstored {SUM_CASE_MARKER}").expect("writing to String cannot fail");
    writeln!(out, "}}\n").expect("writing to String cannot fail");
    writeln!(
        out,
        "func (value {SUM_CARRIER_TYPE}[R]) Case() {SUM_CASE_MARKER} {{"
    )
    .expect("writing to String cannot fail");
    writeln!(out, "\tif value.stored != nil {{").expect("writing to String cannot fail");
    writeln!(out, "\t\treturn value.stored").expect("writing to String cannot fail");
    writeln!(out, "\t}}").expect("writing to String cannot fail");
    writeln!(out, "\tvar row R").expect("writing to String cannot fail");
    writeln!(out, "\treturn row.zeroCase(row)").expect("writing to String cannot fail");
    writeln!(out, "}}\n").expect("writing to String cannot fail");
}

impl GoFacadeShell {
    #[cfg(test)]
    fn render_declaration(&self, out: &mut String) -> Result<(), GoFacadeError> {
        self.render_declaration_with_provenance(out, GoDeclarationProvenance::Live)
    }

    fn render_declaration_with_provenance(
        &self,
        out: &mut String,
        provenance: GoDeclarationProvenance,
    ) -> Result<(), GoFacadeError> {
        let declaration_params = go_type_parameter_declaration(self.id.ordered_keys().len());
        let use_params = go_type_parameter_use(self.id.ordered_keys().len());
        match self.id.kind() {
            FacadeKind::Product => {
                render_deprecation_comment(out, provenance.removed_at_version());
                writeln!(out, "type {}{declaration_params} struct {{", self.name)
                    .expect("writing to String cannot fail");
                for (index, field) in self.fields.iter().enumerate() {
                    render_deprecation_comment_with_indent(
                        out,
                        provenance.removed_at_version(),
                        "\t",
                    );
                    writeln!(out, "\t{field} T{index}").expect("writing to String cannot fail");
                }
                writeln!(out, "}}\n").expect("writing to String cannot fail");
            }
            FacadeKind::Sum => {
                let row = self.row_name.as_ref().expect("a sum shell has a row name");
                let first = self
                    .sum_keys
                    .first()
                    .ok_or_else(|| GoFacadeError::new("a reachable sum shell has no arms"))?;
                render_deprecation_comment(out, provenance.removed_at_version());
                writeln!(out, "type {row}{declaration_params} struct {{")
                    .expect("writing to String cannot fail");
                for (index, helper) in self.sum_keys.iter().enumerate() {
                    writeln!(out, "\t{}[T{index}]", helper.slot_witness)
                        .expect("writing to String cannot fail");
                }
                writeln!(out, "}}\n").expect("writing to String cannot fail");
                render_deprecation_comment(out, provenance.removed_at_version());
                writeln!(
                    out,
                    "func ({row}{use_params}) zeroCase(_ {row}{use_params}) {SUM_CASE_MARKER} {{"
                )
                .expect("writing to String cannot fail");
                writeln!(
                    out,
                    "\treturn {}[{row}{use_params}, T0]{{}}",
                    first.private_case
                )
                .expect("writing to String cannot fail");
                writeln!(out, "}}\n").expect("writing to String cannot fail");
                if let Some(name) = self.standalone_value_name() {
                    render_deprecation_comment(out, provenance.removed_at_version());
                    writeln!(
                        out,
                        "type {name}{declaration_params} = {SUM_CARRIER_TYPE}[{row}{use_params}]\n",
                    )
                    .expect("writing to String cannot fail");
                }
            }
        }
        Ok(())
    }
}

fn go_type_parameter_declaration(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        let names = (0..count)
            .map(|index| format!("T{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("[{names} any]")
    }
}

pub(crate) fn append_type_parameters(existing: &str, extra: &[String]) -> String {
    let mut values = Vec::new();
    if !existing.is_empty() {
        values.push(existing[1..existing.len() - 1].to_owned());
    }
    values.extend(extra.iter().cloned());
    if values.is_empty() {
        String::new()
    } else {
        format!("[{}]", values.join(", "))
    }
}

fn go_type_parameter_use(count: usize) -> String {
    if count == 0 {
        String::new()
    } else {
        let names = (0..count)
            .map(|index| format!("T{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("[{names}]")
    }
}

fn go_role_type(role: Role) -> &'static str {
    match role {
        Role::I8 => "int8",
        Role::I16 => "int16",
        Role::I32 => "int32",
        Role::I64 => "int64",
        Role::I128 | Role::U128 => "*big.Int",
        Role::U8 => "uint8",
        Role::U16 => "uint16",
        Role::U32 => "uint32",
        Role::U64 => "uint64",
        Role::F32 => "float32",
        Role::F64 => "float64",
        Role::Bool => "bool",
        Role::Str => "string",
    }
}

/// Borrowed semantic arena with one declaration-binder substitution context.
struct GoFacadeArenaRef<'site, 'source> {
    site: &'site GoFacadeSite<'source>,
    arena: GoFacadeArenaId,
    substitutions: Arc<BTreeMap<FacadeBinderId, GoFacadeContext>>,
    bound_args: Arc<BTreeMap<FacadeBinderId, GoFacadeTraversal>>,
    active_newtypes: Arc<Vec<QualifiedTypeName>>,
    typed_stages: bool,
    next_index: usize,
}

impl<'site, 'source> Clone for GoFacadeArenaRef<'site, 'source> {
    fn clone(&self) -> Self {
        Self {
            site: self.site,
            arena: self.arena.clone(),
            substitutions: Arc::clone(&self.substitutions),
            bound_args: Arc::clone(&self.bound_args),
            active_newtypes: Arc::clone(&self.active_newtypes),
            typed_stages: self.typed_stages,
            next_index: self.next_index,
        }
    }
}

impl<'site, 'source> GoFacadeArenaRef<'site, 'source> {
    fn plan(&self) -> Result<&'site BoundaryFacadePlan, GoFacadeError> {
        self.site.arena_plan(&self.arena)
    }

    fn root_use(&self) -> Result<GoFacadeUseRef<'site, 'source>, GoFacadeError> {
        let use_id = match &self.arena {
            GoFacadeArenaId::Root => self.site.root.semantic.root(),
            GoFacadeArenaId::TransparentPayload(name) => {
                let (_, payload) = self.site.payload_plan(name)?;
                payload.payload_root()
            }
        };
        self.use_ref(use_id)
    }

    fn use_ref(
        &self,
        use_id: FacadeUseId,
    ) -> Result<GoFacadeUseRef<'site, 'source>, GoFacadeError> {
        let plan = self.plan()?;
        if plan.uses().get(use_id.index()).is_none() {
            return Err(GoFacadeError::new(
                "facade use ID is outside the requested semantic arena",
            ));
        }
        Ok(GoFacadeUseRef {
            site: self.site,
            traversal: GoFacadeTraversal {
                context: GoFacadeContext::use_in(
                    self.arena.clone(),
                    use_id,
                    Arc::clone(&self.substitutions),
                    self.typed_stages,
                    self.next_index,
                ),
                bound_args: Arc::clone(&self.bound_args),
                active_newtypes: Arc::clone(&self.active_newtypes),
            },
        })
    }
}

/// Opaque contextual facade-use cursor.
///
/// The cursor retains source arena/use identity and term-valued declaration
/// substitutions. It can therefore substitute a higher-kinded constructor and
/// later apply it without prematurely rendering either side as `any`.
pub(crate) struct GoFacadeUseRef<'site, 'source> {
    site: &'site GoFacadeSite<'source>,
    traversal: GoFacadeTraversal,
}

impl<'site, 'source> Clone for GoFacadeUseRef<'site, 'source> {
    fn clone(&self) -> Self {
        Self {
            site: self.site,
            traversal: self.traversal.clone(),
        }
    }
}

impl<'site, 'source> GoFacadeUseRef<'site, 'source> {
    pub(crate) fn index_alias_type(&self) -> Result<Option<GoType>, GoFacadeError> {
        let mut declarations = GoIndexDeclarations::default();
        let index = self.site.index_type(&self.traversal, &mut declarations)?;
        Ok(index
            .filter(|index| !declarations.parameters.contains_key(&index.ty))
            .map(|index| index.ty))
    }

    pub(crate) fn index_parameters(&self) -> Result<Vec<(String, String)>, GoFacadeError> {
        let mut declarations = GoIndexDeclarations::default();
        self.site.index_type(&self.traversal, &mut declarations)?;
        Ok(declarations
            .parameters
            .values()
            .map(|index| {
                (
                    index.ty.to_string(),
                    format!("KioIndexKind_{}", index::kind_key(&index.kind)),
                )
            })
            .collect())
    }

    pub(crate) fn index_type(&self) -> Result<Option<GoType>, GoFacadeError> {
        Ok(self
            .site
            .index_type(&self.traversal, &mut GoIndexDeclarations::default())?
            .map(|index| index.ty))
    }
    /// Private converter reuse also preserves the traversal's representation
    /// cut. This is deliberately stricter than public semantic row identity.
    pub(crate) fn stage_host_type(&self) -> &GoType {
        &self.site.stage_host_type
    }

    pub(crate) fn transparent_payload_owner(&self) -> Option<&QualifiedTypeName> {
        let source = self.source()?;
        let GoFacadeArenaId::TransparentPayload(name) = source.arena() else {
            return None;
        };
        let (_, payload) = self.site.payload_plan(name).ok()?;
        (source.use_id() == payload.payload_root()).then_some(name)
    }

    pub(super) fn transparent_payload_stage_field(
        &self,
        field: usize,
    ) -> Option<&QualifiedTypeName> {
        let source = self.source()?;
        let GoFacadeArenaId::TransparentPayload(name) = source.arena() else {
            return None;
        };
        let (_, payload) = self.site.payload_plan(name).ok()?;
        let plan = payload.facade();
        let FacadeUse::Product { args, .. } = plan.use_at(payload.payload_root()) else {
            return None;
        };
        (args.get(field) == Some(&source.use_id())
            && matches!(plan.use_at(source.use_id()), FacadeUse::Forall { .. }))
        .then_some(name)
    }

    pub(crate) fn nominal_arity(&self, name: &QualifiedTypeName) -> Option<usize> {
        self.site.nominals.get(name).map(GoNominalPlan::arity)
    }

    pub(crate) fn same_conversion_use(&self, other: &Self) -> bool {
        std::ptr::eq(self.site, other.site) && self.traversal.same_conversion_use(&other.traversal)
    }

    /// Reuse the site's checked semantic occurrence in a standalone source alias.
    /// A closed alias has no caller binders, selections, or surrounding recursive cut.
    pub(crate) fn closed_source_type(&self, use_id: FacadeUseId) -> Result<GoType, GoFacadeError> {
        self.site.root_facade().use_ref(use_id)?.boundary_type()
    }

    pub(crate) fn source(&self) -> Option<&GoFacadeUseSource> {
        match self.traversal.context.term.as_ref() {
            GoFacadeTerm::Use { source, .. } => Some(source),
            GoFacadeTerm::Erased(_) | GoFacadeTerm::Index(_) | GoFacadeTerm::Native(_) => None,
        }
    }

    pub(crate) fn boundary_type(&self) -> Result<GoType, GoFacadeError> {
        let mut ignored = GoReachability::default();
        match self.site.render_context(&self.traversal, &mut ignored)? {
            GoRenderResult::Complete(complete) => Ok(complete.ty),
            GoRenderResult::Cycle(_) => Ok(GoType::new(ERASED_TYPE)),
        }
    }

    pub(crate) fn view(&self) -> Result<GoFacadeUseView<'site, 'source>, GoFacadeError> {
        self.site.view_context(&self.traversal)
    }
}

/// The live per-use context is distinct from callable-head execution. Only a
/// live site or another paired live context can mint a per-use cursor.
#[derive(Clone, Copy)]
struct GoLiveUseContext<'site, 'source> {
    site: &'site GoFacadeSite<'source>,
}

/// Opaque live post-cut cursor. Paired callable heads and their descendants
/// cannot consume a declaration head again as a generic execution use.
pub(crate) struct GoLiveFacadeUseRef<'site, 'source> {
    live: GoLiveUseContext<'site, 'source>,
    semantic: GoFacadeUseRef<'site, 'source>,
}

impl<'site, 'source> Clone for GoLiveFacadeUseRef<'site, 'source> {
    fn clone(&self) -> Self {
        Self {
            live: self.live,
            semantic: self.semantic.clone(),
        }
    }
}

impl<'site, 'source> GoLiveFacadeUseRef<'site, 'source> {
    fn new(
        live: GoLiveUseContext<'site, 'source>,
        semantic: GoFacadeUseRef<'site, 'source>,
    ) -> Self {
        debug_assert!(std::ptr::eq(live.site, semantic.site));
        Self { live, semantic }
    }

    #[cfg(all(test, feature = "surface"))]
    fn unresolved_source(&self) -> Option<&GoFacadeUseSource> {
        self.semantic.source()
    }

    pub(crate) fn boundary_type(&self) -> Result<GoType, GoFacadeError> {
        self.semantic.boundary_type()
    }

    /// Borrow the paired type/name cursor without transferring live
    /// execution authority. Semantic alias walkers can reuse their one tree
    /// grammar through this view; conversion and invocation still require
    /// the enclosing live cursor.
    pub(crate) fn semantic(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.semantic
    }

    pub(crate) fn bound_binder(&self) -> Option<FacadeBinderId> {
        match self
            .semantic
            .site
            .use_at(&self.semantic.traversal.context)
            .ok()?
        {
            FacadeUse::Bound { binder, .. } => Some(*binder),
            _ => None,
        }
    }

    pub(crate) fn select_forall(&self) -> Result<Option<(GoType, String, Self)>, GoFacadeError> {
        let GoLiveFacadeUseView::Forall { semantic, .. } = self.view()? else {
            return Err(GoFacadeError::new(
                "only a paired Forall stage can select an index",
            ));
        };
        Ok(semantic.selection().map(|(parameter, constraint, result)| {
            (
                parameter.clone(),
                constraint,
                Self::new(self.live, result.clone()),
            )
        }))
    }

    pub(crate) fn view(&self) -> Result<GoLiveFacadeUseView<'site, 'source>, GoFacadeError> {
        let live = self.live;
        Ok(match self.semantic.view()? {
            GoFacadeUseView::Unit => GoLiveFacadeUseView::Unit,
            GoFacadeUseView::Bottom => GoLiveFacadeUseView::Bottom,
            GoFacadeUseView::Erased { reason } => GoLiveFacadeUseView::Erased { reason },
            GoFacadeUseView::ExactHost {
                boundary_type,
                role_adapter,
            } => GoLiveFacadeUseView::ExactHost {
                boundary_type,
                role_adapter,
            },
            GoFacadeUseView::HostCarrier {
                boundary_type,
                carrier,
                arguments,
            } => GoLiveFacadeUseView::HostCarrier {
                boundary_type,
                carrier,
                arguments: arguments
                    .into_iter()
                    .map(|argument| GoLiveFacadeUseRef::new(live, argument))
                    .collect(),
            },
            GoFacadeUseView::Carrier {
                boundary_type,
                carrier,
            } => GoLiveFacadeUseView::Carrier {
                boundary_type,
                carrier,
            },
            GoFacadeUseView::Prepared { boundary_type } => {
                GoLiveFacadeUseView::Prepared { boundary_type }
            }
            GoFacadeUseView::Native { boundary_type } => {
                GoLiveFacadeUseView::Native { boundary_type }
            }
            GoFacadeUseView::Transparent { payload } => GoLiveFacadeUseView::Transparent {
                payload: GoLiveFacadeUseRef::new(live, payload),
            },
            GoFacadeUseView::Product(product) => {
                let fields = product
                    .fields()
                    .iter()
                    .map(|field| GoLiveFacadeUseRef::new(live, field.payload().clone()))
                    .collect();
                GoLiveFacadeUseView::Product {
                    semantic: product,
                    fields,
                }
            }
            GoFacadeUseView::Sum(sum) => {
                let arms = sum
                    .arms()
                    .iter()
                    .map(|arm| GoLiveFacadeUseRef::new(live, arm.payload().clone()))
                    .collect();
                GoLiveFacadeUseView::Sum {
                    semantic: sum,
                    arms,
                }
            }
            GoFacadeUseView::Function(function) => {
                let layout = match live.site.execution_use(function.source()) {
                    Some(BoundaryFacadeExecutionUse::Function(layout)) => layout,
                    Some(_) => {
                        return Err(GoFacadeError::new(
                            "a live Function facade use is not paired with a Function action",
                        ));
                    }
                    None => {
                        return Err(GoFacadeError::new(
                            "a live Function facade use is missing its execution action",
                        ));
                    }
                };
                let slots = function
                    .slots()
                    .iter()
                    .cloned()
                    .map(|slot| GoLiveFacadeUseRef::new(live, slot))
                    .collect();
                let result = GoLiveFacadeUseRef::new(live, function.result().clone());
                GoLiveFacadeUseView::Function {
                    semantic: function,
                    layout,
                    slots,
                    result,
                }
            }
            GoFacadeUseView::Forall(forall) => {
                match live.site.execution_use(forall.source()) {
                    Some(BoundaryFacadeExecutionUse::InvokeForall) => {}
                    Some(_) => {
                        return Err(GoFacadeError::new(
                            "a live Forall facade use is not paired with an InvokeForall action",
                        ));
                    }
                    None => {
                        return Err(GoFacadeError::new(
                            "a live Forall facade use is missing its execution action",
                        ));
                    }
                }
                let result = GoLiveFacadeUseRef::new(live, forall.result().clone());
                GoLiveFacadeUseView::Forall {
                    semantic: forall,
                    result,
                }
            }
        })
    }
}

/// Exhaustive live view. Structural metadata stays in the semantic view while
/// every recursive edge is separately exposed as an unforgeable live cursor.
pub(crate) enum GoLiveFacadeUseView<'site, 'source> {
    Unit,
    Bottom,
    Erased {
        reason: GoErasureReason,
    },
    Prepared {
        boundary_type: GoType,
    },
    Native {
        boundary_type: GoType,
    },
    ExactHost {
        boundary_type: GoType,
        role_adapter: Option<GoRoleAdapter>,
    },
    HostCarrier {
        boundary_type: GoType,
        carrier: GoHostTypeCarrier,
        arguments: Vec<GoLiveFacadeUseRef<'site, 'source>>,
    },
    Carrier {
        boundary_type: GoType,
        carrier: GoNewtypeCarrier,
    },
    Transparent {
        payload: GoLiveFacadeUseRef<'site, 'source>,
    },
    Product {
        semantic: GoProductUse<'site, 'source>,
        fields: Vec<GoLiveFacadeUseRef<'site, 'source>>,
    },
    Sum {
        semantic: GoSumUse<'site, 'source>,
        arms: Vec<GoLiveFacadeUseRef<'site, 'source>>,
    },
    Function {
        semantic: GoFunctionUse<'site, 'source>,
        layout: &'source CallableValueStageLayout,
        slots: Vec<GoLiveFacadeUseRef<'site, 'source>>,
        result: GoLiveFacadeUseRef<'site, 'source>,
    },
    Forall {
        semantic: GoForallUse<'site, 'source>,
        result: GoLiveFacadeUseRef<'site, 'source>,
    },
}

/// Exhaustive contextual facade use seen by the conversion layer.
pub(crate) enum GoFacadeUseView<'site, 'source> {
    Unit,
    Bottom,
    Erased {
        reason: GoErasureReason,
    },
    Prepared {
        boundary_type: GoType,
    },
    Native {
        boundary_type: GoType,
    },
    ExactHost {
        boundary_type: GoType,
        role_adapter: Option<GoRoleAdapter>,
    },
    HostCarrier {
        boundary_type: GoType,
        carrier: GoHostTypeCarrier,
        arguments: Vec<GoFacadeUseRef<'site, 'source>>,
    },
    Carrier {
        boundary_type: GoType,
        carrier: GoNewtypeCarrier,
    },
    Transparent {
        payload: GoFacadeUseRef<'site, 'source>,
    },
    Product(GoProductUse<'site, 'source>),
    Sum(GoSumUse<'site, 'source>),
    Function(GoFunctionUse<'site, 'source>),
    Forall(GoForallUse<'site, 'source>),
}

/// One contextual product field.
pub(crate) struct GoProductFieldUse<'site, 'source> {
    name: GoIdentifier,
    payload: GoFacadeUseRef<'site, 'source>,
}

impl<'site, 'source> GoProductFieldUse<'site, 'source> {
    pub(crate) fn name(&self) -> &GoIdentifier {
        &self.name
    }

    pub(crate) fn payload(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.payload
    }
}

/// Contextual product type and ordered public fields.
pub(crate) struct GoProductUse<'site, 'source> {
    boundary_type: GoType,
    shell: GoFacadeShell,
    fields: Vec<GoProductFieldUse<'site, 'source>>,
}

/// Native parameter presentation without package execution authority.
pub(crate) enum GoPublicParameter<'site, 'source> {
    Value(GoFacadeUseRef<'site, 'source>),
    Product(GoProductUse<'site, 'source>),
}

impl GoPublicParameter<'_, '_> {
    pub(crate) fn boundary_type(&self) -> Result<GoType, GoFacadeError> {
        match self {
            Self::Value(value) => value.boundary_type(),
            Self::Product(product) => Ok(product.boundary_type().clone()),
        }
    }
}

fn public_parameters<'site, 'source>(
    slots: &[GoFacadeUseRef<'site, 'source>],
    layout: &CallableValueStageLayout,
) -> Result<Vec<GoPublicParameter<'site, 'source>>, GoFacadeError> {
    let mut parameters = Vec::with_capacity(layout.source_param_count());
    for source in layout.source_params() {
        let values = &slots[source.facade_slots()];
        match source.adapter() {
            CallableSourceParamAdapter::UnitValue => {}
            CallableSourceParamAdapter::Identity => {
                parameters.push(GoPublicParameter::Value(values[0].clone()));
            }
            CallableSourceParamAdapter::RightNest => {
                let shell = GoFacadeShell::named(
                    source
                        .product_shell()
                        .expect("a grouped product parameter has its exact shell"),
                    &values[0].site.shape_names,
                )?;
                let types = values
                    .iter()
                    .map(GoFacadeUseRef::boundary_type)
                    .collect::<Result<Vec<_>, _>>()?;
                parameters.push(GoPublicParameter::Product(GoProductUse {
                    boundary_type: shell.application(&types)?,
                    fields: shell
                        .fields()
                        .iter()
                        .cloned()
                        .zip(values.iter().cloned())
                        .map(|(name, payload)| GoProductFieldUse { name, payload })
                        .collect(),
                    shell,
                }));
            }
        }
    }
    Ok(parameters)
}

impl<'site, 'source> GoProductUse<'site, 'source> {
    pub(super) fn with_field_types(&self, fields: &[GoType]) -> Result<GoType, GoFacadeError> {
        self.shell.application(fields)
    }

    pub(crate) fn boundary_type(&self) -> &GoType {
        &self.boundary_type
    }

    pub(crate) fn fields(&self) -> &[GoProductFieldUse<'site, 'source>] {
        &self.fields
    }
}

/// One contextual sum arm. Case/constructor helpers are global per semantic
/// key and accept a caller-provided exact Row type.
pub(crate) struct GoSumArmUse<'site, 'source> {
    index: u64,
    payload: GoFacadeUseRef<'site, 'source>,
    payload_type: GoType,
    helper: GoSumKey,
    value_accessor: GoIdentifier,
}

impl<'site, 'source> GoSumArmUse<'site, 'source> {
    pub(crate) fn index(&self) -> u64 {
        self.index
    }

    pub(crate) fn payload(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.payload
    }

    pub(crate) fn semantic_key(&self) -> &SemanticKey {
        &self.helper.key
    }

    pub(crate) fn payload_type(&self) -> &GoType {
        &self.payload_type
    }

    pub(crate) fn value_accessor(&self) -> &GoIdentifier {
        &self.value_accessor
    }

    pub(crate) fn case_type(&self, row_type: &GoType) -> GoType {
        GoType::new(format!(
            "{}[{}, {}]",
            self.helper.public_case, row_type, self.payload_type
        ))
    }

    #[cfg(all(test, feature = "surface"))]
    pub(crate) fn constructor(&self) -> &GoIdentifier {
        &self.helper.constructor
    }

    pub(crate) fn render_constructor(&self, row_type: &GoType, value: &str) -> String {
        format!("{}[{row_type}]({value})", self.helper.constructor)
    }
}

/// Contextual concrete sum alias, its one short Row alias, and ordered arms.
pub(crate) struct GoSumUse<'site, 'source> {
    boundary_type: GoType,
    row_name: Option<GoIdentifier>,
    row_alias: GoType,
    arms: Vec<GoSumArmUse<'site, 'source>>,
}

impl<'site, 'source> GoSumUse<'site, 'source> {
    pub(crate) fn boundary_type(&self) -> &GoType {
        &self.boundary_type
    }

    pub(crate) fn row_alias(&self) -> &GoType {
        &self.row_alias
    }

    pub(crate) fn needs_local_row_alias(&self) -> bool {
        self.row_name.is_none()
    }

    pub(crate) fn arms(&self) -> &[GoSumArmUse<'site, 'source>] {
        &self.arms
    }

    /// Share one short row instantiation across the caller-named cases and constructors.
    pub(crate) fn named_alias(
        &self,
        alias: &GoIdentifier,
        type_parameter_declaration: &str,
        type_arguments: &str,
        removed_at_version: Option<u32>,
        names: impl Fn(&GoSumArmUse<'_, '_>) -> (String, String, Option<String>),
    ) -> Result<GoExactSumAlias, GoFacadeError> {
        let mut declaration = String::new();
        let (row_name, row_type) = if let Some(row) = &self.row_name {
            (row.clone(), self.row_alias.clone())
        } else {
            let row = go_identifier(format!("kioRowFor{alias}"))?;
            writeln!(
                declaration,
                "type {row}{type_parameter_declaration} = {}",
                self.row_alias
            )
            .expect("writing to String cannot fail");
            let row_type = GoType::new(format!("{row}{type_arguments}"));
            (row, row_type)
        };
        render_deprecation_comment(&mut declaration, removed_at_version);
        writeln!(
            declaration,
            "type {alias}{type_parameter_declaration} = {}",
            self.boundary_type
        )
        .expect("writing to String cannot fail");
        let mut claims = vec![(
            GoFacadeScope::Package,
            alias.clone(),
            GoSumAliasNameOwner::Alias {
                row: row_name.clone(),
                alias: alias.clone(),
            },
        )];
        for arm in &self.arms {
            let (case_alias, constructor, payload) = names(arm);
            let payload = payload.as_deref().unwrap_or(arm.payload_type.as_str());
            let case_alias = go_identifier(case_alias)?;
            let constructor = go_identifier(constructor)?;
            let case_type = format!("{}[{row_type}, {payload}]", arm.helper.public_case);
            render_deprecation_comment(&mut declaration, removed_at_version);
            writeln!(
                declaration,
                "type {case_alias}{type_parameter_declaration} = {case_type}"
            )
            .expect("writing to String cannot fail");
            render_deprecation_comment(&mut declaration, removed_at_version);
            writeln!(
                declaration,
                "func {constructor}{type_parameter_declaration}(value {payload}) {alias}{type_arguments} {{"
            )
            .expect("writing to String cannot fail");
            writeln!(
                declaration,
                "\treturn {}",
                arm.render_constructor(&row_type, "value")
            )
            .expect("writing to String cannot fail");
            writeln!(declaration, "}}").expect("writing to String cannot fail");
            claims.push((
                GoFacadeScope::Package,
                case_alias.clone(),
                GoSumAliasNameOwner::Case {
                    row: row_name.clone(),
                    alias: alias.clone(),
                    index: arm.index,
                },
            ));
            claims.push((
                GoFacadeScope::Package,
                constructor.clone(),
                GoSumAliasNameOwner::Constructor {
                    row: row_name.clone(),
                    alias: alias.clone(),
                    index: arm.index,
                },
            ));
        }
        declaration.push('\n');
        let claims = ScopeClaims::try_collect(claims).map_err(|collision| {
            GoFacadeError::new(format!(
                "Go sum alias collision at name {} between {:?} and {:?}",
                collision.name(),
                collision.first_owner(),
                collision.second_owner()
            ))
        })?;
        Ok(GoExactSumAlias {
            claims,
            declaration,
        })
    }
}

/// Owner role for names derived from one caller-supplied stable alias base.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum GoSumAliasNameOwner {
    Alias {
        row: GoIdentifier,
        alias: GoIdentifier,
    },
    Case {
        row: GoIdentifier,
        alias: GoIdentifier,
        index: u64,
    },
    Constructor {
        row: GoIdentifier,
        alias: GoIdentifier,
        index: u64,
    },
}

pub(crate) type GoSumAliasClaims = ScopeClaims<GoFacadeScope, GoIdentifier, GoSumAliasNameOwner>;

/// Fully rendered stable sum-alias surface. Its claims must be folded into
/// the package compositor's one complete validation transaction.
pub(crate) struct GoExactSumAlias {
    claims: GoSumAliasClaims,
    declaration: String,
}

impl GoExactSumAlias {
    pub(crate) fn claims(&self) -> &GoSumAliasClaims {
        &self.claims
    }

    pub(crate) fn declaration(&self) -> &str {
        &self.declaration
    }
}

/// Contextual function type. Slots/result retain their exact source cursors.
pub(crate) struct GoFunctionUse<'site, 'source> {
    source: GoFacadeUseSource,
    boundary_type: GoType,
    slots: Vec<GoFacadeUseRef<'site, 'source>>,
    result: GoFacadeUseRef<'site, 'source>,
    layout: &'source CallableValueStageLayout,
}

impl<'site, 'source> GoFunctionUse<'site, 'source> {
    pub(crate) fn source(&self) -> &GoFacadeUseSource {
        &self.source
    }

    pub(crate) fn boundary_type(&self) -> &GoType {
        &self.boundary_type
    }

    pub(crate) fn slots(&self) -> &[GoFacadeUseRef<'site, 'source>] {
        &self.slots
    }

    pub(crate) fn public_parameters(
        &self,
    ) -> Result<Vec<GoPublicParameter<'site, 'source>>, GoFacadeError> {
        public_parameters(&self.slots, self.layout)
    }

    pub(crate) fn result(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.result
    }
}

/// One erased type stage and its contextual result.
pub(crate) struct GoForallUse<'site, 'source> {
    source: GoFacadeUseSource,
    binder: FacadeBinderId,
    binder_metadata: &'site FacadeBinder,
    result: GoFacadeUseRef<'site, 'source>,
    selection: Option<(GoIndexType, GoFacadeUseRef<'site, 'source>)>,
    boundary_type: GoType,
}

impl<'site, 'source> GoForallUse<'site, 'source> {
    pub(crate) fn source(&self) -> &GoFacadeUseSource {
        &self.source
    }

    pub(crate) fn binder(&self) -> FacadeBinderId {
        self.binder
    }

    pub(crate) fn binder_metadata(&self) -> &FacadeBinder {
        self.binder_metadata
    }

    pub(crate) fn result(&self) -> &GoFacadeUseRef<'site, 'source> {
        &self.result
    }

    pub(crate) fn boundary_type(&self) -> &GoType {
        &self.boundary_type
    }

    pub(crate) fn selection(&self) -> Option<(&GoType, String, &GoFacadeUseRef<'site, 'source>)> {
        self.selection.as_ref().map(|(parameter, result)| {
            (
                &parameter.ty,
                format!("KioIndexKind_{}", index::kind_key(&parameter.kind)),
                result,
            )
        })
    }
}

impl<'a> GoFacadeSite<'a> {
    fn source_of(context: &GoFacadeContext) -> Option<GoFacadeUseSource> {
        match context.term.as_ref() {
            GoFacadeTerm::Use { source, .. } => Some(source.clone()),
            GoFacadeTerm::Erased(_) | GoFacadeTerm::Index(_) | GoFacadeTerm::Native(_) => None,
        }
    }

    fn complete_type(
        &self,
        traversal: &GoFacadeTraversal,
    ) -> Result<GoRenderedType, GoFacadeError> {
        self.complete_type_with_reachability(traversal, &mut GoReachability::default())
    }

    fn complete_type_with_reachability(
        &self,
        traversal: &GoFacadeTraversal,
        reachable: &mut GoReachability,
    ) -> Result<GoRenderedType, GoFacadeError> {
        match self.render_context(traversal, reachable)? {
            GoRenderResult::Complete(complete) => Ok(complete),
            GoRenderResult::Cycle(name) => {
                Ok(GoRenderedType::erased(GoErasureReason::RecursiveBoth(name)))
            }
        }
    }

    fn view_context<'site>(
        &'site self,
        traversal: &GoFacadeTraversal,
    ) -> Result<GoFacadeUseView<'site, 'a>, GoFacadeError> {
        let context = &traversal.context;
        if let GoFacadeTerm::Erased(reason) = context.term.as_ref() {
            return Ok(GoFacadeUseView::Erased {
                reason: reason.clone(),
            });
        }
        if let GoFacadeTerm::Index(index) = context.term.as_ref() {
            return Ok(GoFacadeUseView::Prepared {
                boundary_type: GoType::new(format!("Prepared[{}]", index.ty)),
            });
        }
        if let GoFacadeTerm::Native(ty) = context.term.as_ref() {
            return Ok(GoFacadeUseView::Native {
                boundary_type: ty.clone(),
            });
        }
        let source =
            Self::source_of(context).expect("a non-erased facade context retains one source use");
        match self.use_at(context)? {
            FacadeUse::Unit { .. } => Ok(GoFacadeUseView::Unit),
            FacadeUse::Bottom { .. } => Ok(GoFacadeUseView::Bottom),
            FacadeUse::Bound { binder, .. } => {
                let substituted = self.resolve_bound_traversal(traversal, *binder)?;
                self.view_context(&substituted)
            }
            FacadeUse::Nominal { name, .. } => self.view_nominal(name, &[], traversal),
            FacadeUse::Apply { .. } => {
                match self.resolve_application_head(traversal, Vec::new())? {
                    GoResolvedHead::Nominal {
                        name,
                        arguments,
                        caller,
                    } => self.view_nominal(&name, &arguments, &caller),
                    GoResolvedHead::Erased(reason, _) => {
                        let mut indices = GoIndexDeclarations::default();
                        Ok(match self.index_type(traversal, &mut indices)? {
                            Some(index) => GoFacadeUseView::Prepared {
                                boundary_type: GoType::new(format!("Prepared[{}]", index.ty)),
                            },
                            None => GoFacadeUseView::Erased { reason },
                        })
                    }
                }
            }
            FacadeUse::Product { shell, args, .. } => {
                let rendered = self.complete_type(traversal)?;
                if let Some(GoErasureReason::RecursiveBoth(name)) = rendered.erasure {
                    return Ok(GoFacadeUseView::Erased {
                        reason: GoErasureReason::RecursiveBoth(name),
                    });
                }
                let shell = GoFacadeShell::named(shell, &self.shape_names)?;
                let fields = shell
                    .fields()
                    .iter()
                    .cloned()
                    .zip(args)
                    .map(|(name, use_id)| {
                        Ok(GoProductFieldUse {
                            name,
                            payload: GoFacadeUseRef {
                                site: self,
                                traversal: self.child_traversal(traversal, *use_id)?,
                            },
                        })
                    })
                    .collect::<Result<Vec<_>, GoFacadeError>>()?;
                Ok(GoFacadeUseView::Product(GoProductUse {
                    boundary_type: rendered.ty,
                    fields,
                    shell,
                }))
            }
            FacadeUse::Sum { shell, args, .. } => {
                let rendered = self.complete_type(traversal)?;
                if let Some(GoErasureReason::RecursiveBoth(name)) = rendered.erasure {
                    return Ok(GoFacadeUseView::Erased {
                        reason: GoErasureReason::RecursiveBoth(name),
                    });
                }
                let (row_name, row_alias) = if let Some(row) = self.contextual_sum_rows.get(context)
                {
                    (
                        Some(row.name.clone()),
                        GoType::new(format!("{}{}", row.name, row.type_arguments)),
                    )
                } else if let Some(row) = self.local_sum_rows.get(context) {
                    (None, row.concrete_type.clone())
                } else {
                    return Err(GoFacadeError::new(
                        "contextual sum use was not included in prepared reachability",
                    ));
                };
                let shell = GoFacadeShell::named(shell, &self.shape_names)?;
                let mut arms = Vec::with_capacity(args.len());
                for (index, (helper, use_id)) in shell.sum_keys.iter().zip(args).enumerate() {
                    let payload_traversal = self.child_traversal(traversal, *use_id)?;
                    let payload_type = self.complete_type(&payload_traversal)?.ty;
                    arms.push(GoSumArmUse {
                        index: u64::try_from(index)
                            .map_err(|_| GoFacadeError::new("sum arm index does not fit in u64"))?,
                        payload: GoFacadeUseRef {
                            site: self,
                            traversal: payload_traversal,
                        },
                        payload_type,
                        helper: helper.clone(),
                        value_accessor: go_identifier(SUM_VALUE_ACCESSOR.to_owned())?,
                    });
                }
                Ok(GoFacadeUseView::Sum(GoSumUse {
                    boundary_type: rendered.ty,
                    row_name,
                    row_alias,
                    arms,
                }))
            }
            FacadeUse::Function { slots, result, .. } => {
                let boundary_type = self.complete_type(traversal)?.ty;
                let BoundaryFacadeExecutionUse::Function(layout) = self.presentation_use(&source)
                else {
                    unreachable!("a prepared function has its source-parameter presentation")
                };
                let slots = slots
                    .iter()
                    .map(|use_id| {
                        Ok(GoFacadeUseRef {
                            site: self,
                            traversal: self.child_traversal(traversal, *use_id)?,
                        })
                    })
                    .collect::<Result<Vec<_>, GoFacadeError>>()?;
                let result = GoFacadeUseRef {
                    site: self,
                    traversal: self.child_traversal(traversal, *result)?,
                };
                Ok(GoFacadeUseView::Function(GoFunctionUse {
                    source,
                    boundary_type,
                    slots,
                    result,
                    layout,
                }))
            }
            FacadeUse::Forall { binder, result, .. } => {
                let boundary_type = self.complete_type(traversal)?.ty;
                let selection = if context.typed_stages
                    && self
                        .index_type(traversal, &mut GoIndexDeclarations::default())?
                        .is_some()
                {
                    let parameter = self.forall_parameter(traversal, *binder)?;
                    Some((
                        parameter.clone(),
                        GoFacadeUseRef {
                            site: self,
                            traversal: self.forall_result(
                                traversal,
                                *binder,
                                *result,
                                Some(parameter),
                            )?,
                        },
                    ))
                } else {
                    None
                };
                let result = GoFacadeUseRef {
                    site: self,
                    traversal: self.forall_result(traversal, *binder, *result, None)?,
                };
                let binder_metadata = self.arena_plan(&source.arena)?.binder(*binder);
                Ok(GoFacadeUseView::Forall(GoForallUse {
                    source,
                    binder: *binder,
                    binder_metadata,
                    result,
                    selection,
                    boundary_type,
                }))
            }
        }
    }

    fn view_nominal<'site>(
        &'site self,
        name: &QualifiedTypeName,
        arguments: &[GoFacadeTraversal],
        caller: &GoFacadeTraversal,
    ) -> Result<GoFacadeUseView<'site, 'a>, GoFacadeError> {
        let nominal = self.nominals.get(name).ok_or_else(|| {
            GoFacadeError::new(format!(
                "facade site is missing nominal {}.{}",
                name.module_segments().join("."),
                name.name()
            ))
        })?;
        if arguments.len() != nominal.arity() {
            return Err(GoFacadeError::new(format!(
                "nominal {}.{} expected {} arguments, got {}",
                name.module_segments().join("."),
                name.name(),
                nominal.arity(),
                arguments.len()
            )));
        }
        if let Some(carrier) = self.recursive_skins.get(name) {
            let mut ignored = GoReachability::default();
            let GoRenderResult::Complete(rendered) =
                self.render_carrier(name, carrier, arguments, &mut ignored)?
            else {
                unreachable!("a recursive public skin cuts payload expansion")
            };
            return Ok(match rendered.erasure {
                Some(reason) => GoFacadeUseView::Erased { reason },
                None => GoFacadeUseView::Carrier {
                    boundary_type: rendered.ty,
                    carrier: carrier.clone(),
                },
            });
        }
        match nominal {
            GoNominalPlan::Host {
                binding: BoundaryHostTypeBinding::Role(role),
                exact_boundary_type,
                role_adapter,
                ..
            } => Ok(GoFacadeUseView::ExactHost {
                boundary_type: exact_boundary_type
                    .clone()
                    .unwrap_or_else(|| GoType::new(go_role_type(*role))),
                role_adapter: role_adapter.clone(),
            }),
            GoNominalPlan::Host {
                binding: BoundaryHostTypeBinding::Roleless,
                exact_boundary_type: Some(boundary_type),
                ..
            } => Ok(GoFacadeUseView::ExactHost {
                boundary_type: boundary_type.clone(),
                role_adapter: None,
            }),
            GoNominalPlan::Host {
                parametric_carrier: Some(carrier),
                ..
            } => {
                let mut ignored = GoReachability::default();
                let rendered = match self.render_nominal(name, arguments, caller, &mut ignored)? {
                    GoRenderResult::Complete(rendered) => rendered.ty,
                    GoRenderResult::Cycle(target) => {
                        return Ok(GoFacadeUseView::Erased {
                            reason: GoErasureReason::RecursiveBoth(target),
                        });
                    }
                };
                Ok(GoFacadeUseView::HostCarrier {
                    boundary_type: rendered,
                    carrier: carrier.clone(),
                    arguments: arguments
                        .iter()
                        .cloned()
                        .map(|traversal| GoFacadeUseRef {
                            site: self,
                            traversal,
                        })
                        .collect(),
                })
            }
            GoNominalPlan::Host {
                binding: BoundaryHostTypeBinding::Roleless,
                exact_boundary_type: None,
                ..
            } => Ok(GoFacadeUseView::Erased {
                reason: GoErasureReason::RolelessHost(name.clone()),
            }),
            GoNominalPlan::Carrier { carrier, .. } => {
                let mut reachability = GoReachability::default();
                let rendered =
                    match self.render_nominal(name, arguments, caller, &mut reachability)? {
                        GoRenderResult::Complete(rendered) => rendered,
                        GoRenderResult::Cycle(_) => {
                            unreachable!("a nominal carrier does not expand its payload")
                        }
                    };
                Ok(match rendered.erasure {
                    Some(reason) => GoFacadeUseView::Erased { reason },
                    None => GoFacadeUseView::Carrier {
                        boundary_type: rendered.ty,
                        carrier: carrier.clone(),
                    },
                })
            }
            GoNominalPlan::Transparent { .. } => {
                let mut ignored = GoReachability::default();
                let rendered = match self.render_nominal(name, arguments, caller, &mut ignored)? {
                    GoRenderResult::Complete(complete) => complete,
                    GoRenderResult::Cycle(target) => {
                        GoRenderedType::erased(GoErasureReason::RecursiveBoth(target))
                    }
                };
                if let Some(GoErasureReason::RecursiveBoth(target)) = rendered.erasure {
                    return Ok(GoFacadeUseView::Erased {
                        reason: GoErasureReason::RecursiveBoth(target),
                    });
                }
                let payload = GoFacadeUseRef {
                    site: self,
                    traversal: self.instantiate_payload_traversal(name, arguments, caller)?,
                };
                Ok(GoFacadeUseView::Transparent { payload })
            }
        }
    }
}
