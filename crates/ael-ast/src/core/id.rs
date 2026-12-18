//! Open static identifiers with zero concrete language or ecosystem constants.

use std::borrow::Borrow;

use derive_more::{AsRef, Display};
use serde::Serialize;

macro_rules! define_open_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Display, AsRef,
        )]
        #[as_ref(forward)]
        pub struct $name(&'static str);

        impl $name {
            pub const fn new(id: &'static str) -> Self {
                Self(id)
            }

            pub const fn as_str(self) -> &'static str {
                self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                self.0
            }
        }
    };
}

define_open_id!(LanguageId);
define_open_id!(ProjectModelId);

impl From<LanguageId> for &'static str {
    fn from(id: LanguageId) -> Self {
        id.as_str()
    }
}
