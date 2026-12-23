//! What a text says of a person's looks: skin, eyes, hair and clothes. Clay
//! only reads the lines; who makes the hair and the cloth gives them back
//! as an [`Outfit`](crate::body::Outfit).

/// The value of `key=value`.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Numbers(Vec<f32>),
    /// A word, or a colour as "#rrggbb".
    Words(Vec<String>),
}

/// One line: its plain words and its `key=value` ones.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub line: usize,
    pub words: Vec<String>,
    pub values: Vec<(String, Value)>,
}

/// Only what the text says; the rest is as people usually are.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dress {
    pub skin: Option<Said>,
    pub eyes: Option<Said>,
    pub hair: Option<Said>,
    /// From the skin outward. Empty: `wear none`.
    pub wear: Option<Vec<Said>>,
}
