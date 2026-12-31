//! 計画に出てこない手順のうち、仕様と実装の答えが分かれるもの。

use std::path::Path;

use fsl_testgen_rust::drive::Cause;
use fsl_testgen_rust::{Adapter, AdapterError, Object, Outcome};

/// 最後の1手で、仕様と実装の答えが分かれる手順。
#[derive(Debug, Clone, Copy)]
pub struct Procedure {
    pub id: &'static str,
    pub cause: Cause,
    pub reason: &'static str,
    /// この手順を走らせるアダプタ。 作業場所を受け取る。
    pub connect: fn(&Path) -> Box<dyn Adapter>,
    /// どちらも受理する手。
    pub setup: &'static [Call],
    pub last: Call,
    /// `last` を受理する側。 もう片方は断る。
    pub accepted_by: Side,
}

/// action と、引数の名前と値。
pub type Call = (&'static str, &'static [(&'static str, u64)]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Spec,
    Implementation,
}

/// [`Procedure`] を実装で走らせた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    /// 最後の手の直前の状態。
    pub before: Object,
    /// 最後の手を受理したか。
    pub accepted: bool,
}

impl Procedure {
    /// 手順を実装で走らせる。
    ///
    /// # Errors
    ///
    /// 答えが出なかったとき、最後の手より前で断られたとき。
    pub fn run(&self, work: &Path) -> Result<Ran, AdapterError> {
        let mut adapter = (self.connect)(work);
        adapter.reset()?;
        for call in self.setup {
            if adapter.step(call.0, &params_of(call))? != Outcome::Accepted {
                return Err(AdapterError::caused("手順の途中で断られた", call));
            }
        }
        let before = adapter.observe()?;
        let last = adapter.step(self.last.0, &params_of(&self.last))?;
        Ok(Ran {
            before,
            accepted: last == Outcome::Accepted,
        })
    }
}

/// [`Call`] の引数を、仕様の形で書く。
#[must_use]
pub fn params_of(call: &Call) -> Object {
    call.1
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).into()))
        .collect()
}
