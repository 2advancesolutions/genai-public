//! Check the learning pipeline on a COPY of the real database (the original is never touched).
//! Run: DESKMIND_DATA="<data folder>" cargo test --manifest-path src-tauri/Cargo.toml real_data -- --ignored --nocapture

use crate::{db::Db, learn};
use std::path::PathBuf;

#[test]
#[ignore = "reads a copy of the real GENIQ data folder"]
fn real_data_pipeline() {
    let data = PathBuf::from(std::env::var("DESKMIND_DATA").expect("DESKMIND_DATA"));
    let copy = std::env::temp_dir().join(format!("deskmind-realdata-{}.db", std::process::id()));
    std::fs::copy(data.join("deskmind.db"), &copy).expect("copy db");
    // The database runs in WAL mode: recent writes live in the -wal file next to it.
    for side in ["-wal", "-shm"] {
        let from = data.join(format!("deskmind.db{side}"));
        if from.exists() {
            std::fs::copy(&from, format!("{}{side}", copy.display())).expect("copy side file");
        }
    }
    let db = Db::open(&copy).expect("open copy (runs migrations)");
    for p in db.profiles().unwrap() {
        let chrome = data.join("profiles").join(p.id.to_string()).join("chrome");
        let imported = learn::import_history(&db, p.id, &chrome).unwrap();
        let memories = learn::rebuild_memories(&db, p.id).unwrap();
        let i = learn::insights(&db, p.id, None).unwrap();
        let m = learn::vector_map(&db, p.id).unwrap();
        println!(
            "== {} (id {}): imported {imported} history visits, {memories} memories; sessions {}, app {}, open {}, in front {}, active {}, samples {}, visits {}, readiness {:.0}%",
            p.name, p.id, i.card.sessions, learn::duration(i.card.app_seconds), learn::duration(i.card.open_seconds),
            learn::duration(i.card.focused_seconds), learn::duration(i.card.active_seconds), i.card.samples, i.card.visits, i.card.readiness * 100.0
        );
        println!("   top sites: {:?}", i.sites.iter().take(5).map(|s| (&s.host, s.visits)).collect::<Vec<_>>());
        println!("   transitions seen {}, prediction {:?}", i.transitions_seen, (i.prediction.hit1, i.prediction.hit3, i.prediction.evaluated));
        println!("   map: {} points, {} groups {:?}, variance {:?}", m.points.len(), m.clusters.len(), m.clusters.iter().map(|c| &c.label).collect::<Vec<_>>(), m.variance);
        println!("   recap: {:?}", learn::recap(&db, p.id, None).unwrap().map(|r| r.text));
        let digest = learn::profile_digest(&db, p.id, None).unwrap();
        println!("   digest ({} chars): {}", digest.len(), digest.lines().take(4).collect::<Vec<_>>().join(" | "));
        assert!(m.points.iter().all(|pt| pt.x.is_finite() && pt.y.is_finite()));
    }
    let _ = std::fs::remove_file(&copy);
}
