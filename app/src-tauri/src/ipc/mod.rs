pub mod types;
use serde::{Deserialize, Serialize};

fn required_nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Constant<const EXPECTED: u8>;

impl<const EXPECTED: u8> From<Constant<EXPECTED>> for u8 {
    fn from(_: Constant<EXPECTED>) -> Self {
        EXPECTED
    }
}

impl<const EXPECTED: u8> TryFrom<u8> for Constant<EXPECTED> {
    type Error = &'static str;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value == EXPECTED {
            Ok(Self)
        } else {
            Err("unexpected numeric literal")
        }
    }
}
