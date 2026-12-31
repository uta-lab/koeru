//! 規模の導出の計算（`DEC-GR0QPN` の写し方の14）。
//!
//! 導出の行は、入力と演算で書いてある。 書かれた値を信じず、ここで計算し直す。
//! 文章の式で書いた legacy の行は計算できないので、ここには渡さない。
//!
//! 入力が指せるのは、同じ記録の、自分より上の行だけ。 下の行や自分を指すと「知らない名前」に
//! なるので、循環を別に調べなくてよい。

use std::collections::BTreeMap;

use crate::knowledge::design::Calculation;

/// 計算し直した値と書かれた値を、同じとみなす相対の差。 102 × 8.3 のような小数の積は、
/// 書いた値と最後の桁まで一致しない。
const TOLERANCE: f64 = 1e-9;

/// 導出の1行が、計算できない・書かれた値と合わない理由。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DerivationError {
    /// `op` が `product` でも `sum` でもない（書かれていないものも）。
    UnknownOperation,
    /// `inputs` が1件以上の表の配列でないか、入力の1件が「`ref` だけ」でも「名前と単位と数」
    /// でもない。
    UnreadableInputs,
    /// `ref` が、この行より上に無い名前を指す。
    UnknownReference {
        name: String,
    },
    /// 同じ名前の行が上にある。 どちらを指すのか決まらない。
    DuplicateName,
    ValueNotNumber,
    /// 測っていない係数を含むのに、値が書いてある。
    ValueWithoutBasis,
    Mismatch {
        written: f64,
        computed: f64,
    },
    /// 行の `unit` が、入力の単位から決まる単位と違う。
    UnitMismatch,
}

/// 上の行の、計算した値と単位。
type Known<'a> = BTreeMap<&'a str, (Option<f64>, Option<&'a str>)>;

/// 1行を計算した結果。
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Evaluated {
    /// 計算した値。 測っていない係数を含む行と、計算できない行には無い。
    pub(crate) value: Option<f64>,
    pub(crate) errors: Vec<DerivationError>,
}

/// 行を上から順に計算する。 結果の並びは `rows` と同じ。
pub(crate) fn evaluate(rows: &[Calculation<'_>]) -> Vec<Evaluated> {
    let mut known = Known::new();
    rows.iter()
        .map(|row| {
            let mut out = evaluate_row(row, &known);
            if let Some(name) = row.name()
                && known.insert(name, (out.value, row.unit())).is_some()
            {
                out.errors.push(DerivationError::DuplicateName);
            }
            out
        })
        .collect()
}

fn evaluate_row(row: &Calculation<'_>, known: &Known<'_>) -> Evaluated {
    let mut errors = Vec::new();
    let mut inputs: Vec<Option<f64>> = Vec::new();
    let mut units: Vec<Option<&str>> = Vec::new();
    if !row.has_readable_inputs() {
        errors.push(DerivationError::UnreadableInputs);
    }
    let written = row.inputs();
    for input in &written {
        if !input.is_well_formed() {
            errors.push(DerivationError::UnreadableInputs);
        } else if let Some(name) = input.reference() {
            match known.get(name) {
                Some((value, unit)) => {
                    inputs.push(*value);
                    units.push(*unit);
                }
                None => errors.push(DerivationError::UnknownReference {
                    name: name.to_owned(),
                }),
            }
        } else {
            inputs.push(input.value());
            units.push(input.unit());
        }
    }
    let inputs: Option<Vec<f64>> = inputs.into_iter().collect();
    let computed = match (row.op(), inputs) {
        (Some("product"), Some(inputs)) => Some(inputs.iter().product::<f64>()),
        (Some("sum"), Some(inputs)) => Some(inputs.iter().sum::<f64>()),
        (Some("product" | "sum"), None) => None,
        _ => {
            errors.push(DerivationError::UnknownOperation);
            None
        }
    };
    if row.has_unreadable_value() {
        errors.push(DerivationError::ValueNotNumber);
    }
    // 計算できない行の値は、比べる相手が無い。 直す所は、もう `errors` にある。
    if !errors.is_empty() {
        return Evaluated {
            value: None,
            errors,
        };
    }
    match (row.value(), computed) {
        (Some(_), None) => errors.push(DerivationError::ValueWithoutBasis),
        (Some(written), Some(computed)) if !is_close(written, computed) => {
            errors.push(DerivationError::Mismatch { written, computed });
        }
        _ => {}
    }
    if !units_agree(row, &units) {
        errors.push(DerivationError::UnitMismatch);
    }
    Evaluated {
        value: computed,
        errors,
    }
}

/// `computed` があふれて無限大になると、許す差も無限大になり、どんな値とも合ってしまう。
fn is_close(written: f64, computed: f64) -> bool {
    computed.is_finite()
        && (written - computed).abs() <= TOLERANCE * written.abs().max(computed.abs())
}

/// 和は、入力の単位が全部、行と同じこと。 積は、約分した単位が行と同じこと。
/// 単位の書いていない行は、読み込みの側が落とす。
fn units_agree(row: &Calculation<'_>, inputs: &[Option<&str>]) -> bool {
    let (Some(unit), Some(inputs)) = (
        row.unit(),
        inputs.iter().copied().collect::<Option<Vec<&str>>>(),
    ) else {
        return true;
    };
    if row.op() == Some("sum") {
        inputs.iter().all(|input| *input == unit)
    } else {
        reduced(inputs) == reduced([unit])
    }
}

/// 掛け合わせた単位を約分した、分子と分母。 `倍` は単位を変えない。
fn reduced<'a>(units: impl IntoIterator<Item = &'a str>) -> (Vec<&'a str>, Vec<&'a str>) {
    let (mut over, mut under) = (Vec::new(), Vec::new());
    for unit in units {
        let (numerator, denominator) = unit
            .split_once('/')
            .map_or((unit, None), |(n, d)| (n, Some(d)));
        if numerator != "倍" {
            over.push(numerator);
        }
        under.extend(denominator);
    }
    under.retain(|d| match over.iter().position(|n| n == d) {
        Some(at) => {
            over.swap_remove(at);
            false
        }
        None => true,
    });
    over.sort_unstable();
    under.sort_unstable();
    (over, under)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;

    use super::*;
    use crate::knowledge::design::Design;
    use crate::repo::RepoView;

    /// `rows`（`[[derived]]` の中身）を持つ規模を読んで計算する。
    fn evaluated(rows: &[&str]) -> Vec<Evaluated> {
        let mut body =
            "schema = 'workload'\nid = 'workload:fix'\ntitle = '規模'\nscope = '範囲'\n".to_owned();
        for row in rows {
            body.push_str("\n[[derived]]\n");
            body.push_str(row);
            body.push('\n');
        }
        let files = BTreeMap::from([("meta/verification/workloads/fix.toml".to_owned(), body)]);
        let design = Design::load(&RepoView::in_memory(Path::new("/fixture"), files));
        assert_eq!(design.issues(), &[]);
        let object = design.objects().next().expect("規模が載る");
        evaluate(
            &object
                .as_workload()
                .expect("規模として読める")
                .calculations(),
        )
    }

    fn errors_of(rows: &[&str]) -> Vec<DerivationError> {
        evaluated(rows).into_iter().flat_map(|e| e.errors).collect()
    }

    const LINES: &str = "name = '行'\nunit = '行'\nop = 'product'\nvalue = 936\ninputs = [{ name = 'a', value = 312, unit = '行/音階' }, { name = 'b', value = 3, unit = '音階' }]";

    #[test]
    fn 積と和を計算し_上の行を指せる() {
        let out = evaluated(&[
            LINES,
            "name = '合計'\nunit = '行'\nop = 'sum'\nvalue = 940\ninputs = [{ ref = '行' }, { name = 'c', value = 4, unit = '行' }]",
        ]);
        let values: Vec<Option<f64>> = out.iter().map(|e| e.value).collect();
        assert_eq!(values, vec![Some(936.0), Some(940.0)]);
        assert!(out.iter().all(|e| e.errors.is_empty()));
    }

    /// 102 × 8.3 は、2進の小数では 846.6 ちょうどにならない。
    #[test]
    fn 小数の積の最後の桁の差は食い違いにしない() {
        let row = "name = 'x'\nunit = '秒'\nop = 'product'\nvalue = 846.6\ninputs = [{ name = 'a', value = 102, unit = '単位' }, { name = 'b', value = 8.3, unit = '秒/単位' }]";
        assert_eq!(errors_of(&[row]), Vec::new());
        assert_eq!(
            errors_of(&[&row.replace("846.6", "846.7")]).len(),
            1,
            "1桁違えば食い違い"
        );
    }

    #[test]
    fn 書いてある値が計算と違えば食い違いとして出る() {
        assert_eq!(
            errors_of(&[&LINES.replace("936", "444")]),
            vec![DerivationError::Mismatch {
                written: 444.0,
                computed: 936.0
            }]
        );
    }

    /// 値の無い行を指す行も、値を持てない。
    #[test]
    fn 測っていない係数を含む行に値を書くと落ちる() {
        let pending = "name = '時間'\nunit = '秒'\nop = 'product'\ninputs = [{ ref = '行' }, { name = 'c', unit = '秒/行' }]";
        let after = "name = '合計'\nunit = '秒'\nop = 'product'\ninputs = [{ ref = '時間' }]";
        let out = evaluated(&[LINES, pending, after]);
        assert_eq!(out[1], Evaluated::default());
        assert_eq!(out[2], Evaluated::default());

        for rows in [
            [LINES, &format!("{pending}\nvalue = 1"), after],
            [LINES, pending, &format!("{after}\nvalue = 1")],
        ] {
            assert_eq!(errors_of(&rows), vec![DerivationError::ValueWithoutBasis]);
        }
    }

    /// 入力の単位から決まる単位と違う `unit` は、値が合っていても落ちる。
    #[test]
    fn 単位が入力と合わない行は落ちる() {
        let row = |op: &str, unit: &str, input: &str| {
            format!(
                "name = 'x'\nunit = '{unit}'\nop = '{op}'\ninputs = [{{ ref = '行' }}, {{ name = 'c', unit = '{input}' }}]"
            )
        };
        for (op, unit, input) in [
            ("product", "秒", "秒/行"),
            ("product", "行", "倍"),
            ("product", "行/日", "倍/日"),
            ("sum", "行", "行"),
        ] {
            let row = row(op, unit, input);
            assert_eq!(errors_of(&[LINES, &row]), Vec::new(), "{row}");
        }
        for (op, unit, input) in [
            ("product", "MB", "秒/行"),
            ("product", "行", "秒/行"),
            ("product", "秒", "秒/音階"),
            ("sum", "行", "モーラ"),
            ("sum", "秒", "行"),
        ] {
            let row = row(op, unit, input);
            assert_eq!(
                errors_of(&[LINES, &row]),
                vec![DerivationError::UnitMismatch],
                "{row}"
            );
        }
        assert_eq!(
            errors_of(&[&LINES.replacen("unit = '行'", "unit = 'MB'", 1)]),
            vec![DerivationError::UnitMismatch],
            "値が合っていても落ちる"
        );
    }

    #[test]
    fn 積があふれた行は_どの値とも合わない() {
        let row = "name = 'x'\nunit = '行'\nop = 'product'\nvalue = 1\ninputs = [{ name = 'a', value = 1e308, unit = '行' }, { name = 'b', value = 10, unit = '倍' }]";
        assert_eq!(
            errors_of(&[row]),
            vec![DerivationError::Mismatch {
                written: 1.0,
                computed: f64::INFINITY
            }]
        );
    }

    /// 上の行だけを指せるので、自分を指す行も、互いを指す行も、ここで落ちる。
    #[test]
    fn 上に無い名前を指すと落ちる() {
        let row = |name: &str, target: &str| {
            format!(
                "name = '{name}'\nunit = '行'\nop = 'product'\ninputs = [{{ ref = '{target}' }}]"
            )
        };
        for (rows, unknown) in [
            (vec![row("a", "無い")], "無い"),
            (vec![row("a", "a")], "a"),
            (vec![row("a", "b"), row("b", "a")], "b"),
        ] {
            let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
            assert_eq!(
                errors_of(&rows),
                vec![DerivationError::UnknownReference {
                    name: unknown.to_owned()
                }],
                "{rows:?}"
            );
        }
    }

    #[test]
    fn 同じ名前の行は落ちる() {
        assert_eq!(
            errors_of(&[LINES, LINES]),
            vec![DerivationError::DuplicateName]
        );
    }

    #[test]
    fn 計算できない書き方は落ちる() {
        assert_eq!(
            errors_of(&[&LINES.replace("product", "average")]),
            vec![DerivationError::UnknownOperation]
        );
        assert_eq!(
            errors_of(&[&LINES.replace("936", "'多い'")]),
            vec![DerivationError::ValueNotNumber]
        );
        for inputs in [
            "[]",
            "'行'",
            "[1, 2]",
            "[{ ref = '行', value = 3 }]",
            "[{ value = 3, unit = '行' }]",
            "[{ name = 'a', value = 3 }]",
            "[{ name = 'a', value = '三', unit = '行' }]",
            "[{ name = 'a', value = nan, unit = '行' }]",
        ] {
            let row = format!("name = 'x'\nunit = '行'\nop = 'product'\ninputs = {inputs}");
            assert_eq!(
                errors_of(&[LINES, &row]),
                vec![DerivationError::UnreadableInputs],
                "{inputs}"
            );
        }
    }
}
