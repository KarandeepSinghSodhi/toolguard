use serde::{Deserialize, Serialize};
use std::fmt;

/// Audit flag recording a single mutation made during argument coercion.
/// These flags are serialized into telemetry spans and logs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CoercionFlag {
    /// A numeric string literal was safely converted to an integer.
    StringToInteger {
        path: String,
        original: String,
        coerced: i64,
    },
    /// A numeric string literal was safely converted to a floating point number.
    StringToFloat {
        path: String,
        original: String,
        coerced: f64,
    },
    /// A case-insensitive boolean string ("true", "false", "True") was converted to a bool.
    StringToBoolean {
        path: String,
        original: String,
        coerced: bool,
    },
    /// A primitive (number or boolean) was converted to its string representation.
    PrimitiveToString {
        path: String,
        original: String,
        coerced: String,
    },
    /// A bare scalar value was wrapped into a single-element array where schema expected array.
    WrappedScalarInArray { path: String },
    /// An enum value was matched case-insensitively against the allowed schema enum values.
    EnumCaseNormalized {
        path: String,
        original: String,
        matched: String,
    },
    /// An enum value with a single typo (Levenshtein distance <= 1) was matched unambiguously.
    EnumFuzzyMatched {
        path: String,
        original: String,
        matched: String,
        distance: usize,
    },
    /// An unknown property was pruned from the argument payload.
    PrunedUnknownProperty { path: String, key: String },
    /// A missing property was populated using its explicit JSON Schema default value.
    InjectedDefaultValue {
        path: String,
        key: String,
        default_value: serde_json::Value,
    },
}

impl CoercionFlag {
    pub fn path(&self) -> &str {
        match self {
            CoercionFlag::StringToInteger { path, .. } => path,
            CoercionFlag::StringToFloat { path, .. } => path,
            CoercionFlag::StringToBoolean { path, .. } => path,
            CoercionFlag::PrimitiveToString { path, .. } => path,
            CoercionFlag::WrappedScalarInArray { path } => path,
            CoercionFlag::EnumCaseNormalized { path, .. } => path,
            CoercionFlag::EnumFuzzyMatched { path, .. } => path,
            CoercionFlag::PrunedUnknownProperty { path, .. } => path,
            CoercionFlag::InjectedDefaultValue { path, .. } => path,
        }
    }

    pub fn flag_name(&self) -> &'static str {
        match self {
            CoercionFlag::StringToInteger { .. } => "StringToInteger",
            CoercionFlag::StringToFloat { .. } => "StringToFloat",
            CoercionFlag::StringToBoolean { .. } => "StringToBoolean",
            CoercionFlag::PrimitiveToString { .. } => "PrimitiveToString",
            CoercionFlag::WrappedScalarInArray { .. } => "WrappedScalarInArray",
            CoercionFlag::EnumCaseNormalized { .. } => "EnumCaseNormalized",
            CoercionFlag::EnumFuzzyMatched { .. } => "EnumFuzzyMatched",
            CoercionFlag::PrunedUnknownProperty { .. } => "PrunedUnknownProperty",
            CoercionFlag::InjectedDefaultValue { .. } => "InjectedDefaultValue",
        }
    }
}

impl fmt::Display for CoercionFlag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoercionFlag::StringToInteger {
                path,
                original,
                coerced,
            } => {
                write!(f, "{path}: string \"{original}\" -> integer {coerced}")
            }
            CoercionFlag::StringToFloat {
                path,
                original,
                coerced,
            } => {
                write!(f, "{path}: string \"{original}\" -> float {coerced}")
            }
            CoercionFlag::StringToBoolean {
                path,
                original,
                coerced,
            } => {
                write!(f, "{path}: string \"{original}\" -> boolean {coerced}")
            }
            CoercionFlag::PrimitiveToString {
                path,
                original,
                coerced,
            } => {
                write!(f, "{path}: primitive {original} -> string \"{coerced}\"")
            }
            CoercionFlag::WrappedScalarInArray { path } => {
                write!(f, "{path}: wrapped scalar into single-element array")
            }
            CoercionFlag::EnumCaseNormalized {
                path,
                original,
                matched,
            } => {
                write!(
                    f,
                    "{path}: enum case normalized \"{original}\" -> \"{matched}\""
                )
            }
            CoercionFlag::EnumFuzzyMatched {
                path,
                original,
                matched,
                distance,
            } => {
                write!(
                    f,
                    "{path}: enum typo corrected (dist {distance}) \"{original}\" -> \"{matched}\""
                )
            }
            CoercionFlag::PrunedUnknownProperty { path, key } => {
                write!(f, "{path}: pruned unknown property \"{key}\"")
            }
            CoercionFlag::InjectedDefaultValue {
                path,
                key,
                default_value,
            } => {
                write!(
                    f,
                    "{path}: injected schema default for \"{key}\" -> {default_value}"
                )
            }
        }
    }
}
