//! Content-interpretation registry: what each interpretation
//! declares about its documents' primary units.
//!
//! Unit *identity* is interpretation-owned; unit *counting* is
//! executed by the storage format (see
//! [`StorageFormat::primary_unit_count`]). Several interpretations
//! can share one storage format while naming their primary units
//! differently — specifications count requirements in Markdown
//! today; a future Markdown proof interpretation would count
//! theorems through the same format. This module is the single
//! federation point for those declarations, seeded by the
//! interpretation layer exactly as diagnostic detail codes are
//! seeded in their producing registries: consumers (the survey)
//! look declarations up here and never hardcode interpretation
//! or unit names themselves.
//!
//! [`StorageFormat::primary_unit_count`]: crate::format::StorageFormat::primary_unit_count

/// One interpretation's primary-unit declaration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrimaryUnitDescriptor {
    /// Singular name of one primary unit, used as the counting
    /// noun on census surfaces (for example `requirement`,
    /// pluralized by count at render).
    pub unit_name: &'static str,
}

/// Returns the primary-unit declaration for a content
/// interpretation, or `None` when the interpretation declares no
/// primary units (census surfaces then report null counts under
/// a null unit name).
pub fn primary_unit_descriptor(
    interpretation: &str,
) -> Option<PrimaryUnitDescriptor> {
    match interpretation {
        "delta-specification" => Some(PrimaryUnitDescriptor {
            unit_name: "requirement",
        }),
        _ => None,
    }
}
