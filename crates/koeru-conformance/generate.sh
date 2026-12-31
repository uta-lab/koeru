#!/usr/bin/env bash
# 仕様から試験を作り直す（`DEC-3Q4MW2`）。 仕様か fslc を変えたら走らせる。
#
#   crates/koeru-conformance/generate.sh           作り直して置き換える
#   crates/koeru-conformance/generate.sh --check   作り直して、コミットした生成物と比べる
set -euo pipefail

cd "$(dirname "$0")/../.."

mode="${1:-write}"
case "$mode" in
write | --check) ;;
*)
  echo "使い方: $0 [--check]" >&2
  exit 2
  ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# 仕様のパスと、つなぐモジュールの名前。
generate() {
  local spec="$1" module="$2" out="$work/$2" file dest differs=0
  local tests="crates/koeru-conformance/tests/$module"
  mkdir "$out"
  fslc testgen-input "$spec" >"$out/fresh.json"
  # 到達例はソルバが選ぶので、環境で変わる。 仕様が同じあいだは、コミットした列を使う。
  cargo run --quiet --locked --package fsl-testgen-rust --bin fsl-testgen-witness -- \
    "$spec" "$out/fresh.json" "$tests/witnesses.json" "$out"
  fsl-testgen generate --target rust --input "$out/input.json" --out-dir "$out"
  # `main.rs` はつなぐ前の雛形。 つないだものは手で書いてある。
  for file in witnesses.json suite.rs spec.rs; do
    case "$file" in
    spec.rs) dest="crates/koeru-conformance/src/$module/spec.rs" ;;
    *) dest="$tests/$file" ;;
    esac
    if [ "$mode" = write ]; then
      cp "$out/$file" "$dest"
    elif ! diff -u "$dest" "$out/$file"; then
      echo "$dest が $spec と合わない。 crates/koeru-conformance/generate.sh で作り直す" >&2
      differs=1
    fi
  done
  return "$differs"
}

# つないだ仕様。 `src/lib.rs` の `ALL` と揃える。
generate meta/specs/requirements/align-review.fsl align_review
generate meta/specs/requirements/project-lifecycle.fsl project_lifecycle
generate meta/specs/design/project-storage.fsl project_storage
generate meta/specs/requirements/recording-input.fsl recording_input
