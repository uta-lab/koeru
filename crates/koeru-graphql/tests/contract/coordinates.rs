//! SDL を座標（`型.欄`、`型.欄(引数)`、`enum.値`、`union|型`、`型&interface`）の表に
//! 開いて比べる。
//!
//! `Schema` の `==` では、違った場所が分からない。 説明は比べない。 正本は canonical で、
//! 実行時の説明は Rust の doc コメントにすぎない（`DEC-TNRJ1G`）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use apollo_compiler::ast::{DirectiveList, FieldDefinition, InputValueDefinition};
use apollo_compiler::collections::HashMap;
use apollo_compiler::schema::{ExtendedType, Implementers};
use apollo_compiler::validation::Valid;
use apollo_compiler::{Name, Schema};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    signature: String,
    /// この座標を持つ型。
    owner: String,
    /// ここから届く型。
    refs: Vec<String>,
    /// 未実装の一覧に書けるか。 書けるのは object の欄と root だけ。
    ///
    /// enum の値・union の型・input の欄・`implements` は、使う欄を実装した時点で
    /// 揃っていないと契約にならない。
    may_wait: bool,
}

pub(crate) type Coordinates = BTreeMap<String, Entry>;

/// SDL を読む。 妥当でなければ、診断の文面を出して落とす。
pub(crate) fn parse(source: &str) -> Valid<Schema> {
    Schema::parse_and_validate(source, "schema.graphql")
        .unwrap_or_else(|e| panic!("SDL が妥当でない:\n{}", e.errors))
}

/// ディレクトリの `*.graphql` すべてを1つの schema として読む。
pub(crate) fn parse_dir(dir: &Path) -> Valid<Schema> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{} を読めない: {e}", dir.display()))
        .map(|entry| entry.expect("一覧を読めること").path())
        .filter(|path| path.extension().is_some_and(|x| x == "graphql"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "{} に SDL が無い", dir.display());
    let mut builder = Schema::builder();
    for file in files {
        let text = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("{} を読めない: {e}", file.display()));
        builder = builder.parse(text, &file);
    }
    let schema = builder
        .build()
        .unwrap_or_else(|e| panic!("canonical SDL を組めない:\n{}", e.errors));
    schema
        .validate()
        .unwrap_or_else(|e| panic!("canonical SDL が妥当でない:\n{}", e.errors))
}

fn deprecation(directives: &DirectiveList) -> String {
    directives.get("deprecated").map_or_else(String::new, |d| {
        let reason = d
            .arguments
            .iter()
            .find(|a| a.name == "reason")
            .map(|a| a.value.to_string())
            .unwrap_or_default();
        format!(" @deprecated({reason})")
    })
}

fn input_signature(value: &InputValueDefinition) -> String {
    let default = value
        .default_value
        .as_ref()
        .map_or_else(String::new, |v| format!(" = {v}"));
    format!("{}{default}{}", value.ty, deprecation(&value.directives))
}

struct Table {
    entries: Coordinates,
    implementers: HashMap<Name, Implementers>,
}

impl Table {
    fn put(&mut self, key: String, owner: &str, signature: String, refs: &[&str]) {
        self.entries.insert(
            key,
            Entry {
                signature,
                owner: owner.to_owned(),
                refs: refs.iter().map(|&r| r.to_owned()).collect(),
                may_wait: false,
            },
        );
    }

    /// 待てる座標として入れる。
    fn put_waitable(&mut self, key: String, owner: &str, signature: String, refs: &[&str]) {
        self.put(key.clone(), owner, signature, refs);
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.may_wait = true;
        }
    }

    fn field(&mut self, owner: &str, name: &Name, field: &FieldDefinition, may_wait: bool) {
        let key = format!("{owner}.{name}");
        let signature = format!("{}{}", field.ty, deprecation(&field.directives));
        let ty = field.ty.inner_named_type();
        // interface を返す欄からは、それを実装する型のどれもが返りうる。
        let concrete: Vec<Name> = self
            .implementers
            .get(ty)
            .map(|i| i.objects.iter().cloned().collect())
            .unwrap_or_default();
        let refs: Vec<&str> = std::iter::once(ty)
            .chain(&concrete)
            .map(Name::as_str)
            .collect();
        if may_wait {
            self.put_waitable(key, owner, signature, &refs);
        } else {
            self.put(key, owner, signature, &refs);
        }
        for arg in &field.arguments {
            self.put(
                format!("{owner}.{name}({})", arg.name),
                owner,
                input_signature(arg),
                &[arg.ty.inner_named_type().as_str()],
            );
        }
    }
}

/// schema を座標の表にする。 組み込みの型と directive は数えない。
pub(crate) fn coordinates(schema: &Schema) -> Coordinates {
    let mut table = Table {
        entries: Coordinates::new(),
        implementers: schema.implementers_map(),
    };
    let roots = [
        ("query", &schema.schema_definition.query),
        ("mutation", &schema.schema_definition.mutation),
        ("subscription", &schema.schema_definition.subscription),
    ];
    for (kind, root) in roots {
        if let Some(root) = root {
            let name = root.name.as_str();
            table.put_waitable(format!("schema.{kind}"), "schema", name.to_owned(), &[name]);
        }
    }
    for (name, ty) in &schema.types {
        if ty.is_built_in() {
            continue;
        }
        let owner = name.as_str();
        let mut kind = |signature: String| table.put(owner.to_owned(), owner, signature, &[]);
        match ty {
            ExtendedType::Scalar(scalar) => {
                let url = scalar
                    .directives
                    .get("specifiedBy")
                    .and_then(|d| d.arguments.first())
                    .map(|a| a.value.to_string())
                    .unwrap_or_default();
                kind(format!("scalar {url}"));
            }
            ExtendedType::Object(object) => {
                kind("type".to_owned());
                for i in &object.implements_interfaces {
                    let interface = i.name.as_str();
                    table.put(
                        format!("{owner}&{interface}"),
                        owner,
                        "implements".to_owned(),
                        &[interface],
                    );
                }
                for (name, field) in &object.fields {
                    table.field(owner, name, field, true);
                }
            }
            ExtendedType::Interface(interface) => {
                kind("interface".to_owned());
                for (name, field) in &interface.fields {
                    table.field(owner, name, field, false);
                }
            }
            ExtendedType::Union(union) => {
                kind("union".to_owned());
                for m in &union.members {
                    let member = m.name.as_str();
                    table.put(
                        format!("{owner}|{member}"),
                        owner,
                        "member".to_owned(),
                        &[member],
                    );
                }
            }
            ExtendedType::Enum(values) => {
                kind("enum".to_owned());
                for (name, value) in &values.values {
                    table.put(
                        format!("{owner}.{name}"),
                        owner,
                        format!("value{}", deprecation(&value.directives)),
                        &[],
                    );
                }
            }
            ExtendedType::InputObject(input) => {
                kind("input".to_owned());
                for (name, field) in &input.fields {
                    table.put(
                        format!("{owner}.{name}"),
                        owner,
                        input_signature(field),
                        &[field.ty.inner_named_type().as_str()],
                    );
                }
            }
        }
    }
    table.entries
}

/// root から届く型の座標だけを残す。
///
/// `implements` で届いただけの interface（`Problem`）からは、それを実装する型へたどらない。
/// どの欄もその interface を返さないので、実装する型は union から届いたものだけが返る。
fn reachable(entries: Coordinates) -> Coordinates {
    let mut seen = BTreeSet::from(["schema".to_owned()]);
    loop {
        let found: Vec<String> = entries
            .values()
            .filter(|e| seen.contains(&e.owner))
            .flat_map(|e| e.refs.iter().cloned())
            .collect();
        let before = seen.len();
        seen.extend(found);
        if seen.len() == before {
            break;
        }
    }
    entries
        .into_iter()
        .filter(|(_, e)| seen.contains(&e.owner))
        .collect()
}

/// 一覧を読む。 空行と `#` の行は飛ばす。
pub(crate) fn pending_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// canonical から一覧を引いた残りと、実行時の SDL の違い（`DEC-TNRJ1G`）。 無ければ空。
pub(crate) fn drift(
    canonical: &Coordinates,
    runtime: &Coordinates,
    pending: &BTreeSet<String>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut expected = canonical.clone();
    for name in pending {
        match canonical.get(name) {
            None => problems.push(format!("一覧にあるのに SDL に無い: {name}")),
            Some(e) if !e.may_wait => {
                problems.push(format!("一覧に書けるのは型の欄だけ: {name}"));
            }
            Some(_) if runtime.contains_key(name) => {
                problems.push(format!("実装したのに一覧に残っている: {name}"));
            }
            Some(_) => {
                let argument = format!("{name}(");
                expected.retain(|key, _| key != name && !key.starts_with(&argument));
            }
        }
    }
    let expected = reachable(expected);
    for (key, entry) in runtime {
        match expected.get(key) {
            None if canonical.contains_key(key) => {
                // 一覧が欄を引いたせいで届かなくなった型。 上の「残っている」が理由を言う。
                if problems.is_empty() {
                    problems.push(format!("実装にだけ届く: {key}"));
                }
            }
            None => problems.push(format!("実装にだけある: {key}: {}", entry.signature)),
            Some(want) if want.signature != entry.signature => problems.push(format!(
                "形が違う: {key}: SDL は `{}`、実装は `{}`",
                want.signature, entry.signature
            )),
            Some(_) => {}
        }
    }
    for (key, entry) in &expected {
        if !runtime.contains_key(key) {
            problems.push(format!("実装にも一覧にも無い: {key}: {}", entry.signature));
        }
    }
    problems
}

/// 実装から一覧を作り直す。 実装にある型の、実装に無い欄を並べる。
pub(crate) fn unimplemented(canonical: &Coordinates, runtime: &Coordinates) -> Vec<String> {
    canonical
        .iter()
        .filter(|(key, e)| {
            e.may_wait
                && !runtime.contains_key(*key)
                && (e.owner == "schema" || runtime.contains_key(&e.owner))
        })
        .map(|(key, _)| key.clone())
        .collect()
}
