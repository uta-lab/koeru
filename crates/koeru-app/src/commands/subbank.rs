//! 枠の識別子のうち、旧いコマンドがまだ使うもの。 枠を読む・直す口は GraphQL
//! （`graphql_subbank`）にある。

use koeru_model::id::SubbankId;

/// 指した枠の識別子を読む。 読めない識別子は、この版に無いものとして扱う。
pub(crate) fn subbank_id(s: &str) -> Option<SubbankId> {
    s.parse().ok().map(SubbankId::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 読めない識別子はこの版に無い枠として扱う() {
        assert_eq!(subbank_id("12"), Some(SubbankId::new(12)));
        assert_eq!(subbank_id("s12"), None);
    }
}
