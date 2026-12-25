//! The language of the engine's messages for the person. The caller names it; the engine keeps no global state (its jobs run on their own threads).

/// Polish is the original wording; English is its translation. The plain (`Display`, `label`, `explain`) forms are Polish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MsgLang {
    /// Polish.
    #[default]
    Pl,
    /// English.
    En,
}
