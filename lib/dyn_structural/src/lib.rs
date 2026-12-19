use std::any::{Any, TypeId};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

pub use dyn_structural_macros::{register, structural};

#[doc(hidden)]
pub use erased_serde;
#[doc(hidden)]
pub use inventory;
#[doc(hidden)]
pub use serde;
#[doc(hidden)]
pub use serde_json;

#[doc(hidden)]
pub struct Candidate {
    pub trait_id: fn() -> TypeId,
    pub name: &'static str,
    pub try_de: fn(&Value) -> Result<Box<dyn Any>, serde_json::Error>,
}

inventory::collect!(Candidate);

#[doc(hidden)]
pub fn deserialize_dyn<'de, Tr, D>(d: D) -> Result<Box<Tr>, D::Error>
where
    Tr: ?Sized + 'static,
    D: Deserializer<'de>,
{
    use serde::de::Error;

    let v = Value::deserialize(d)?;
    let want = TypeId::of::<Tr>();

    let mut hits: Vec<(&'static str, Box<dyn Any>)> = Vec::new();
    let mut errs: Vec<String> = Vec::new();

    for c in inventory::iter::<Candidate> {
        if (c.trait_id)() != want {
            continue;
        }
        match (c.try_de)(&v) {
            Ok(b) => hits.push((c.name, b)),
            Err(e) => errs.push(format!("  {}: {}", c.name, e)),
        }
    }

    match hits.len() {
        1 => {
            let (_, any) = hits.pop().unwrap();
            let boxed = any
                .downcast::<Box<Tr>>()
                .map_err(|_| D::Error::custom("internal error: registry type mismatch"))?;
            Ok(*boxed)
        }
        0 if errs.is_empty() => Err(D::Error::custom(
            "no implementors registered for this trait",
        )),
        0 => Err(D::Error::custom(format!(
            "no type matched:\n{}",
            errs.join("\n")
        ))),
        _ => {
            let mut names: Vec<_> = hits.iter().map(|(n, _)| *n).collect();
            names.sort_unstable();
            Err(D::Error::custom(format!(
                "ambiguous, matched: {}",
                names.join(", ")
            )))
        }
    }
}


pub struct Structural<T: ?Sized>(pub Box<T>);

impl<T: ?Sized + erased_serde::Serialize> Serialize for Structural<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        erased_serde::serialize(&*self.0, s)
    }
}

impl<'de, T: ?Sized + 'static> Deserialize<'de> for Structural<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        deserialize_dyn::<T, D>(d).map(Structural)
    }
}