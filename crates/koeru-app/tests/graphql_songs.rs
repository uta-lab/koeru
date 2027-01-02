//! 曲の読みと操作が、旧コマンドと同じ `Studio` の手と同じ結果になる（`DEC-NWRM7M`）。
//!
//! 画面と同じ IPC から引き、同じ音源を `Studio` の側からも引いて突き合わせる。
//!
//! `Studio::open` は MFA のモデルを読むので、`tests/project_lifecycle.rs` と同じ理由で
//! 書いていない OS 向けの組み立てからは外す。

#![cfg(all(target_os = "macos", not(koeru_force_unsupported_backend)))]
#![cfg(feature = "test-hooks")]

mod support;

use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use koeru_app_lib::Studio;
use koeru_app_lib::commands::AppState;
use koeru_app_lib::studio::AddSubbank;
use koeru_core::db::Ledger;
use koeru_core::inventory::UnitSet;
use koeru_core::order::Mode;
use koeru_core::tone::name;
use serde_json::{Value, json};
use tauri::test::MockRuntime;
use tauri::{App, Manager as _, WebviewWindow};
use uuid::Uuid;

const USTX: &str = r"name: New Project
resolution: 480
tempos:
- position: 0
  bpm: 96
tracks:
- track_name: 主旋律
voice_parts:
- name: Part1
  track_no: 0
  position: 0
  notes:
  - position: 0
    duration: 480
    tone: 62
    lyric: さ
  - position: 480
    duration: 480
    tone: 72
    lyric: く
  - position: 960
    duration: 480
    tone: 62
    lyric: ら
wave_parts: []
";

const SONGS: &str = "query Songs($lease: ProjectLease!) {
  project(lease: $lease) {
    ... on Project {
      displayName
      method
      voice {
        covered required rings { covered total } color { hue chroma lightness }
        songsInBank singableSongs imageColor
      }
      repertoire {
        bank {
          id title moraCount singability singable
          coverage { covered required missingUnits missingRows estimatedSeconds }
          key { transpose recommendedTranspose nearRecordedTones rescuingTone { name } }
          range { low { name } high { name } }
          plan { rows { id prompt } covers unreachable estimatedSeconds }
        }
        songs {
          id title inBank license noteCount
          notes(window: { offset: 0, limit: 1000 }) {
            total items { id lyric tone { name } ticks }
          }
        }
        previewLatency { case count }
      }
      recording {
        subbanks { progress { rows } }
        rows(window: { offset: 0, limit: 1000 }) { total items { id prompt } }
      }
    }
  }
}";

const DRAFTS: &str = "query Drafts($file: FileInput!) {
  songFileDrafts(input: { file: $file }) {
    __typename
    ... on SongFileDrafts {
      drafts { titleHint noteCount lowest { name } highest { name } }
    }
    ... on Problem { code message }
  }
}";

const IMPORT: &str = "mutation Import($lease: ProjectLease!, $id: OperationId!, $file: FileInput!,
    $titles: [String!]!) {
  importSongs(input: { lease: $lease, operationId: $id, file: $file, titles: $titles }) {
    receipt { commit replayed }
    outcome {
      __typename
      ... on SongsImported { songs { id title noteCount } }
      ... on InvalidRequest { violations { field code } }
      ... on Problem { code message }
    }
  }
}";

const RENAME: &str = "mutation Rename($lease: ProjectLease!, $id: OperationId!, $song: SongId!,
    $title: String!) {
  renameSong(input: { lease: $lease, operationId: $id, song: $song, title: $title }) {
    receipt { commit replayed }
    outcome { __typename ... on SongRenamed { song { title } } ... on Problem { code message } }
  }
}";

const TRANSPOSE: &str = "mutation Transpose($lease: ProjectLease!, $id: OperationId!,
    $song: SongId!, $semitones: Int!) {
  transposeSong(input: { lease: $lease, operationId: $id, song: $song, semitones: $semitones }) {
    outcome {
      __typename
      ... on SongTransposed { song { key { transpose } } }
      ... on Problem { code }
    }
  }
}";

const REMOVE: &str = "mutation Remove($lease: ProjectLease!, $id: OperationId!, $song: SongId!) {
  removeSongFromBank(input: { lease: $lease, operationId: $id, song: $song }) {
    outcome { __typename ... on SongBankChanged { song { inBank } } ... on Problem { code } }
  }
}";

const ADD: &str = "mutation Add($lease: ProjectLease!, $id: OperationId!, $song: SongId!) {
  addSongToBank(input: { lease: $lease, operationId: $id, song: $song }) {
    outcome { __typename ... on SongBankChanged { song { inBank } } ... on Problem { code } }
  }
}";

const REPACK: &str = "mutation Repack($lease: ProjectLease!, $id: OperationId!,
    $selections: [SongSelectionInput!]!) {
  repackRecordingList(input: { lease: $lease, operationId: $id, selections: $selections }) {
    receipt { commit }
    outcome {
      __typename
      ... on RecordingListRepacked { addedRows }
      ... on Problem { code }
    }
  }
}";

const SING: &str = "mutation Sing($lease: ProjectLease!, $song: SongId!) {
  singSong(input: { lease: $lease, song: $song }) {
    outcome { __typename ... on Problem { code message } }
  }
}";

struct Fixture {
    root: PathBuf,
    app: App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
}

impl Fixture {
    /// 音源を作り、`setup` を当ててから、画面と同じ組み立てに載せて開く。
    fn new(tag: &str, setup: impl FnOnce(&mut Studio)) -> (Self, Uuid) {
        let root =
            std::env::temp_dir().join(format!("koeru-graphql-songs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut studio = Studio::open(root.join("library")).expect("ライブラリを開ける");
        let id = studio.create_project("試験").expect("作れる");
        studio.open_project(id).expect("開ける");
        setup(&mut studio);
        studio.close_project().expect("閉じられる");
        let operations = json!({
            "songs": SONGS, "drafts": DRAFTS, "import": IMPORT, "rename": RENAME,
            "transpose": TRANSPOSE, "remove": REMOVE, "add": ADD, "repack": REPACK,
            "sing": SING,
        });
        let (app, window) = support::app(&root, &operations);
        app.manage(AppState::new(studio));
        app.state::<AppState>().open_project(id).expect("開ける");
        (Self { root, app, window }, id)
    }

    fn lease(&self) -> String {
        self.app
            .state::<AppState>()
            .project_runtime()
            .expect("開いている")
            .lease()
            .to_string()
    }

    fn old<T>(&self, run: impl FnOnce(&mut Studio) -> T) -> T {
        run(&mut self.app.state::<AppState>().test_lock_studio())
    }

    /// `errors` の無い応答の `data`。
    fn data(&self, operation: &str, variables: Value) -> Value {
        let response = self.raw(operation, variables);
        assert!(response.get("errors").is_none(), "{response}");
        response["data"].clone()
    }

    fn raw(&self, operation: &str, variables: Value) -> Value {
        support::execute(&self.window, operation, variables).expect("運び口が応答を返すこと")
    }

    fn project(&self) -> Value {
        self.data("songs", json!({ "lease": self.lease() }))["project"].clone()
    }

    /// 取り込んだ曲の `(識別子, 題)`。
    fn titles(&self) -> Vec<(String, String)> {
        self.old(|s| s.all_songs().expect("読める"))
            .into_iter()
            .map(|(id, song, _)| (id, song.title))
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn op() -> String {
    Uuid::new_v4().to_string()
}

fn file(bytes: &str) -> Value {
    json!({ "name": "さくら.ustx", "content": STANDARD.encode(bytes) })
}

/// 運び口の JSON を読むと、小数は末尾の1桁がずれうる。
fn assert_seconds(got: &Value, want: f64) {
    let got = got.as_f64().expect("数");
    assert!((got - want).abs() < 1e-9, "{got} != {want}");
}

fn with_song(s: &mut Studio) {
    s.import_songs(USTX.as_bytes(), "さくら.ustx", &["さくら".to_owned()])
        .expect("取り込める");
}

fn singability(s: koeru_core::song::Singability) -> &'static str {
    match s.as_str() {
        "Complete" => "COMPLETE",
        "WithFallback" => "WITH_FALLBACK",
        _ => "UNAVAILABLE",
    }
}

/// 曲の一覧、中身、あと録る行、声の姿が、旧コマンドの手と同じになる。 音階の枠が
/// 2つあると、計画の行は台帳の行（枠ごと）を指す。
#[test]
fn 曲の読みは_旧コマンドと同じになる() {
    let (fixture, _) = Fixture::new("read", |s| {
        s.add_subbank(&AddSubbank {
            voice_color: None,
            preset: "single",
            tone: 72,
            after: None,
        })
        .expect("台帳を書ける")
        .expect("足せる");
        with_song(s);
        let first = s.all_songs().expect("読める").remove(0).0;
        s.set_song_in_bank(&first, false).expect("外せる");
    });
    let project = fixture.project();

    let old_status = fixture.old(|s| s.song_status().expect("読める"));
    let bank = project["repertoire"]["bank"].as_array().expect("配列");
    assert_eq!(bank.len(), old_status.len());
    assert!(!bank.is_empty(), "バンクに曲があること");
    let rows: Vec<&Value> = project["recording"]["rows"]["items"]
        .as_array()
        .expect("配列")
        .iter()
        .collect();
    for (song, old) in bank.iter().zip(&old_status) {
        assert_eq!(song["id"], old.id);
        assert_eq!(song["title"], old.title);
        assert_eq!(song["moraCount"], old.total_moras);
        assert_eq!(song["singability"], singability(old.singability));
        assert_eq!(song["singable"], old.singability.is_singable());
        assert_eq!(
            song["coverage"],
            json!({
                "covered": old.covered,
                "required": old.required,
                "missingUnits": old.missing_units,
                "missingRows": old.missing_rows,
                "estimatedSeconds": song["coverage"]["estimatedSeconds"],
            })
        );
        assert_seconds(&song["coverage"]["estimatedSeconds"], old.seconds);
        assert_eq!(
            song["key"],
            json!({
                "transpose": old.range_fit.transpose,
                "recommendedTranspose": old.recommended_transpose,
                "nearRecordedTones": old.range_fit.is_previewable(),
                "rescuingTone": old.rescuing_tone.map(|t| json!({ "name": name(t) })),
            })
        );
        assert_eq!(
            song["range"],
            json!(old.range.map(
                |(low, high)| json!({ "low": { "name": name(low) }, "high": { "name": name(high) } })
            ))
        );
        // 何も録っていないので、計画は状態が数える行と秒を、台帳の行で言う。
        let plan = &song["plan"];
        let planned = plan["rows"].as_array().expect("配列");
        assert_eq!(planned.len(), old.missing_rows, "{song}");
        assert!(planned.iter().all(|r| rows.contains(&r)), "{song}");
        assert_seconds(&plan["estimatedSeconds"], old.seconds);
        assert_eq!(
            plan["covers"].as_u64().expect("数") + plan["unreachable"].as_u64().expect("数"),
            u64::try_from(old.missing_units).expect("入る")
        );
    }

    let old_songs = fixture.old(|s| s.all_songs().expect("読める"));
    let songs = project["repertoire"]["songs"].as_array().expect("配列");
    assert_eq!(songs.len(), old_songs.len());
    for (song, (id, old, in_bank)) in songs.iter().zip(&old_songs) {
        assert_eq!(song["id"], *id);
        assert_eq!(song["title"], old.title);
        assert_eq!(song["inBank"], *in_bank);
        assert_eq!(song["license"], old.provenance.license);
        assert_eq!(song["noteCount"], old.notes.len());
        assert_eq!(song["notes"]["total"], old.notes.len());
        let notes: Vec<Value> = song["notes"]["items"]
            .as_array()
            .expect("配列")
            .iter()
            .map(|n| json!([n["lyric"], n["tone"]["name"], n["ticks"]]))
            .collect();
        let want: Vec<Value> = old
            .notes
            .iter()
            .map(|n| json!([n.lyric, name(n.midi), n.ticks]))
            .collect();
        assert_eq!(notes, want);
    }
    assert_eq!(project["repertoire"]["previewLatency"], json!([]));

    let voice = fixture.old(|s| s.voice_state().expect("読める"));
    assert_eq!(project["displayName"], voice.display_name);
    assert_eq!(project["method"], "SINGLE");
    let rows: u64 = project["recording"]["subbanks"]
        .as_array()
        .expect("配列")
        .iter()
        .map(|b| b["progress"]["rows"].as_u64().expect("数"))
        .sum();
    assert_eq!(rows, u64::from(voice.rows));
    assert_eq!(
        project["voice"],
        json!({
            "covered": voice.covered,
            "required": voice.required,
            "rings": voice.rings.iter()
                .map(|(covered, total)| json!({ "covered": covered, "total": total }))
                .collect::<Vec<_>>(),
            "color": voice.color.map(|c| json!({
                "hue": c.hue, "chroma": c.chroma_t, "lightness": c.lightness_t,
            })),
            "songsInBank": voice.songs_in_bank,
            "singableSongs": voice.singable_songs,
            "imageColor": Value::Null,
        })
    );
}

#[test]
fn 題とキーとバンクの出し入れは_旧コマンドと同じに台帳へ効く() {
    let (fixture, _) = Fixture::new("intent", with_song);
    let lease = fixture.lease();
    let (song, _) = fixture.titles().pop().expect("取り込んだ曲がある");

    let rename = |id: &str, target: &str, title: &str| {
        fixture.data(
            "rename",
            json!({ "lease": lease, "id": id, "song": target, "title": title }),
        )["renameSong"]
            .clone()
    };
    let id = op();
    let renamed = rename(&id, &song, " 春 ");
    assert_eq!(renamed["outcome"]["__typename"], "SongRenamed", "{renamed}");
    assert_eq!(renamed["outcome"]["song"]["title"], "春");
    assert_eq!(renamed["receipt"]["replayed"], false);
    assert_eq!(renamed["receipt"]["commit"], "COMMITTED");
    assert_eq!(rename(&id, &song, " 春 ")["receipt"]["replayed"], true);
    assert_eq!(
        rename(&id, &song, "夏")["outcome"]["__typename"],
        "OperationIdReused"
    );

    for (target, title, branch) in [
        (song.as_str(), "  ", "InvalidRequest"),
        ("koeru-no-such-song", "冬", "ReferenceNotFound"),
    ] {
        let old = fixture
            .old(|s| s.rename_song(target, title))
            .expect_err("断る");
        let refused = rename(&op(), target, title);
        assert_eq!(refused["outcome"]["__typename"], branch, "{refused}");
        assert_eq!(refused["outcome"]["code"], old.code);
        assert_eq!(refused["outcome"]["message"], old.message);
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED");
    }
    assert!(fixture.titles().contains(&(song.clone(), "春".to_owned())));

    let moved = fixture.data(
        "transpose",
        json!({ "lease": lease, "id": op(), "song": song, "semitones": -3 }),
    );
    assert_eq!(
        moved["transposeSong"]["outcome"]["song"]["key"]["transpose"],
        -3
    );
    let status = fixture.old(|s| s.song_status().expect("読める"));
    let moved = status.iter().find(|s| s.id == song).expect("バンクにある");
    assert_eq!(moved.range_fit.transpose, -3);
    // 範囲の外は、この union に枝が無い。
    let refused = fixture.raw(
        "transpose",
        json!({ "lease": lease, "id": op(), "song": song, "semitones": 13 }),
    );
    assert_eq!(
        refused["errors"][0]["extensions"]["code"], "song.transpose_out_of_range",
        "{refused}"
    );

    let in_bank = || {
        fixture
            .old(|s| s.all_songs().expect("読める"))
            .into_iter()
            .find(|(id, ..)| *id == song)
            .expect("ある")
            .2
    };
    let removed = fixture.data(
        "remove",
        json!({ "lease": lease, "id": op(), "song": song }),
    );
    assert_eq!(
        removed["removeSongFromBank"]["outcome"]["song"]["inBank"],
        false
    );
    assert!(!in_bank());
    let added = fixture.data("add", json!({ "lease": lease, "id": op(), "song": song }));
    assert_eq!(added["addSongToBank"]["outcome"]["song"]["inBank"], true);
    assert!(in_bank());
}

#[test]
fn 取り込みの下見と確定は_旧コマンドと同じになる() {
    let (fixture, _) = Fixture::new("import", |_| {});
    let lease = fixture.lease();

    let drafts = fixture.data("drafts", json!({ "file": file(USTX) }));
    let old = fixture.old(|s| {
        s.song_file_preview(USTX.as_bytes(), "さくら.ustx")
            .expect("読める")
    });
    let want: Vec<Value> = old
        .iter()
        .map(|song| {
            let (low, high) = song.range().expect("ノートがある");
            json!({
                "titleHint": song.title,
                "noteCount": song.notes.len(),
                "lowest": { "name": name(low) },
                "highest": { "name": name(high) },
            })
        })
        .collect();
    assert_eq!(drafts["songFileDrafts"]["drafts"], json!(want));

    let unreadable = USTX.replace("lyric: く", "lyric: ku ku");
    for bytes in [unreadable.as_str(), "曲ではない"] {
        let old = fixture
            .old(|s| s.song_file_preview(bytes.as_bytes(), "さくら.ustx"))
            .expect_err("読めない");
        let refused = fixture.data("drafts", json!({ "file": file(bytes) }));
        let refused = &refused["songFileDrafts"];
        assert_eq!(refused["__typename"], "InvalidRequest", "{refused}");
        assert_eq!(refused["code"], old.code);
        assert_eq!(refused["message"], old.message);
    }

    let before = fixture.titles().len();
    let import = |id: &str, bytes: &str, titles: &[&str]| {
        fixture.data(
            "import",
            json!({ "lease": lease, "id": id, "file": file(bytes), "titles": titles }),
        )["importSongs"]
            .clone()
    };
    for (bytes, titles, field) in [
        (USTX, [" "].as_slice(), "titles"),
        (USTX, [].as_slice(), "titles"),
        (unreadable.as_str(), ["さくら"].as_slice(), "file"),
        ("曲ではない", ["さくら"].as_slice(), "file"),
    ] {
        let refused = import(&op(), bytes, titles);
        assert_eq!(
            refused["outcome"]["__typename"], "InvalidRequest",
            "{refused}"
        );
        assert_eq!(refused["outcome"]["violations"][0]["field"], field);
        assert_eq!(refused["receipt"]["commit"], "NOT_COMMITTED", "{refused}");
    }
    assert_eq!(fixture.titles().len(), before);

    let id = op();
    let imported = import(&id, USTX, &["さくら"]);
    assert_eq!(
        imported["outcome"]["__typename"], "SongsImported",
        "{imported}"
    );
    assert_eq!(imported["receipt"]["commit"], "COMMITTED");
    let songs = imported["outcome"]["songs"].clone();
    let (song, title) = fixture.titles().pop().expect("入っている");
    assert_eq!(
        songs,
        json!([{ "id": song, "title": title, "noteCount": 3 }])
    );
    let again = import(&id, USTX, &["さくら"]);
    assert_eq!(again["receipt"]["replayed"], true);
    assert_eq!(again["outcome"]["songs"], songs);
    assert_eq!(fixture.titles().len(), before + 1);
}

/// 同じ中身の音源を2つ作り、片方は GraphQL、もう片方は旧コマンドの手で詰め直す。
#[test]
fn 詰め直しは_旧コマンドと同じ行を足す() {
    let (fixture, new) = Fixture::new("repack", with_song);
    let twin = fixture.old(|s| {
        let id = s.create_project("対").expect("作れる");
        s.open_project(id).expect("開ける");
        with_song(s);
        id
    });
    let prompts = || -> Vec<Value> {
        fixture.project()["recording"]["rows"]["items"]
            .as_array()
            .expect("配列")
            .iter()
            .map(|r| r["prompt"].clone())
            .collect()
    };
    let state = fixture.app.state::<AppState>();

    state.open_project(twin).expect("開ける");
    let (song, _) = fixture.titles().pop().expect("ある");
    let added = fixture.old(|s| {
        s.repack_for_selection(&[(song, vec![(1, 3)])])
            .expect("詰め直せる")
    });
    let want = prompts();
    assert!(added > 0, "足す行があること");

    state.open_project(new).expect("開ける");
    let lease = fixture.lease();
    let (song, _) = fixture.titles().pop().expect("ある");
    let notes: Vec<Value> = fixture.project()["repertoire"]["songs"]
        .as_array()
        .expect("配列")
        .iter()
        .find(|s| s["id"] == song)
        .expect("ある")["notes"]["items"]
        .as_array()
        .expect("配列")
        .iter()
        .map(|n| n["id"].clone())
        .collect();
    let repack = |first: &Value, last: &Value| {
        fixture.data(
            "repack",
            json!({
                "lease": lease,
                "id": op(),
                "selections": [{ "song": song, "spans": [{ "first": first, "last": last }] }],
            }),
        )["repackRecordingList"]
            .clone()
    };

    let reversed = repack(&notes[2], &notes[1]);
    assert_eq!(
        reversed["outcome"]["__typename"], "InvalidRequest",
        "{reversed}"
    );
    let unknown = repack(&notes[0], &json!("koeru-no-such-note"));
    assert_eq!(
        unknown["outcome"]["__typename"], "ReferenceNotFound",
        "{unknown}"
    );

    let repacked = repack(&notes[1], &notes[2]);
    assert_eq!(repacked["outcome"]["addedRows"], added, "{repacked}");
    assert_eq!(repacked["receipt"]["commit"], "COMMITTED");
    assert_eq!(prompts(), want);
}

/// 曲の操作でバンクの曲に要る音が揃ったら、被覆効率へ移ったことを台帳に残し、
/// そのあと曲を足しても曲バンク優先へ戻さない（`REQ-H7KYYF`）。
#[test]
fn 曲の操作で曲が揃ったら_そのあと曲を足しても録る順は戻らない() {
    let ust = |lyric: &str, midi: i32| {
        format!(
            "[#VERSION]\nUST Version1.2\n[#SETTING]\nTempo=150.00\n[#0000]\nLength=480\n\
             Lyric={lyric}\nNoteNum={midi}\n[#TRACKEND]\n"
        )
    };
    for (operation, field, branch) in [
        ("transpose", "transposeSong", "SongTransposed"),
        ("remove", "removeSongFromBank", "SongBankChanged"),
    ] {
        // 7半音上の枠の1行目（「あ い う え お」）だけを録り、曲は録っていない枠の `い`。
        let mut tone = 0;
        let mut song = String::new();
        let (fixture, _) = Fixture::new(&format!("order-{operation}"), |s| {
            tone = s.subbanks().expect("読める")[0].tone;
            let recorded = s
                .add_subbank(&AddSubbank {
                    voice_color: None,
                    preset: "single",
                    tone: tone + 7,
                    after: None,
                })
                .expect("台帳を書ける")
                .expect("足せる");
            let row = Ledger::open(s.project_dir().expect("開いている").db_path())
                .expect("開ける")
                .unrecorded_rows_of(recorded.id, UnitSet::Core)
                .expect("引ける")
                .remove(0)
                .id;
            s.seed_material_for_test(&row).expect("素材を置ける");
            song = s
                .import_songs(ust("い", tone).as_bytes(), "試験.ust", &["試験".to_owned()])
                .expect("取り込める")
                .remove(0)
                .0;
            for (other, _, _) in s.all_songs().expect("読める") {
                if other != song {
                    s.set_song_in_bank(&other, false).expect("外せる");
                }
            }
        });
        let lease = fixture.lease();
        let mode = || {
            let runtime = fixture
                .app
                .state::<AppState>()
                .project_runtime()
                .expect("開いている");
            let session = runtime.read(runtime.lease()).expect("読める");
            session.recording_order().expect("並べられる").mode
        };
        assert_eq!(mode(), Mode::SongBankFirst, "{operation}: 前提");

        let mut variables = json!({ "lease": lease, "id": op(), "song": song });
        if operation == "transpose" {
            variables["semitones"] = json!(7);
        }
        let done = fixture.data(operation, variables);
        assert_eq!(done[field]["outcome"]["__typename"], branch, "{done}");
        assert_eq!(mode(), Mode::CoverageEfficiency, "{operation}");

        let imported = fixture.data(
            "import",
            json!({
                "lease": lease,
                "id": op(),
                "file": { "name": "試験.ust", "content": STANDARD.encode(ust("ん", tone)) },
                "titles": ["試験"],
            }),
        );
        assert_eq!(
            imported["importSongs"]["outcome"]["__typename"], "SongsImported",
            "{imported}"
        );
        assert_eq!(mode(), Mode::CoverageEfficiency, "{operation}: 曲を足した");
    }
}

/// 鳴らせる長さが足りない曲と、無い曲は、旧コマンドと同じ文で断る。 出力は開かない。
#[test]
fn 歌わせられない理由は_旧コマンドと同じになる() {
    let (fixture, _) = Fixture::new("sing", with_song);
    let lease = fixture.lease();
    let (song, _) = fixture.titles().pop().expect("ある");
    for (target, branch) in [
        (song.as_str(), "ActionRejected"),
        ("koeru-no-such-song", "ReferenceNotFound"),
    ] {
        let old = fixture.old(|s| s.sing_song(target)).expect_err("断る");
        let refused = fixture.data("sing", json!({ "lease": lease, "song": target }));
        let outcome = &refused["singSong"]["outcome"];
        assert_eq!(outcome["__typename"], branch, "{refused}");
        assert_eq!(outcome["code"], old.code);
        assert_eq!(outcome["message"], old.message);
    }
}
