//! Live check against real Chrome (opens two windows for a few seconds, then quits that Chrome).
//! Run: cargo test --manifest-path src-tauri/Cargo.toml live_chrome -- --ignored --nocapture

use crate::{chrome, layout, pages};
use deskmind_platform::Rect;
use serde_json::json;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens real Chrome windows"]
async fn live_chrome_round_trip() {
    let root = std::env::temp_dir().join(format!("deskmind-selftest-{}", std::process::id()));
    let data = root.join("data");
    let profile = root.join("profile");
    pages::ensure_static(&data).unwrap();

    let started = std::time::Instant::now();
    let chrome = chrome::connect(&root.join("chrome"), true).await.unwrap().expect("chrome");
    println!("chrome pid {} connected in {:?}", chrome.pid, started.elapsed());

    let a = chrome.open_window(&[pages::slot_page_url(&data, 1, 1, "selftest").unwrap()]).await.unwrap();
    let b = chrome
        .open_window(&[pages::slot_page_url(&data, 2, 1, "selftest").unwrap(), "about:blank".into()])
        .await
        .unwrap();
    chrome.set_bounds(a, Rect { x: 60.0, y: 80.0, width: 620.0, height: 460.0 }).await.unwrap();
    chrome.set_bounds(b, Rect { x: 720.0, y: 80.0, width: 620.0, height: 460.0 }).await.unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;

    let live = layout::live_browsers(&chrome).await.unwrap();
    for (lb, w) in &live {
        println!(
            "Browser {} window {} desktop {:?} here {} bounds {:?} tabs {}",
            lb.number, lb.window_id, lb.desktop, lb.on_current_desktop, lb.bounds, w.tabs.len()
        );
    }
    assert_eq!(live.len(), 2, "two windows");
    assert_eq!(live[0].0.window_id, a, "the left window is Browser 1");
    assert_eq!(live[1].1.tabs.len(), 2, "second window has two tabs");
    if cfg!(target_os = "macos") {
        assert!(live.iter().all(|(b, _)| b.desktop.is_some()), "every window's desktop is known");
    }

    // An image page in Browser 2's first tab.
    let sha = "ab".repeat(32);
    std::fs::create_dir_all(profile.join("images")).unwrap();
    let img = image::RgbImage::from_fn(64, 40, |x, _| image::Rgb([200, (x * 3) as u8, 90]));
    img.save(profile.join("images").join(format!("{sha}.png"))).unwrap();
    let page = pages::image_page(&profile, &sha, "png", "selftest.png").unwrap();
    let url = pages::file_url(&page).unwrap().to_string();
    let first_tab = live[1].1.tabs[0].target_id.clone();
    chrome.navigate(&first_tab, &url).await.unwrap();
    tokio::time::sleep(Duration::from_millis(700)).await;
    let after = layout::live_browsers(&chrome).await.unwrap();
    let shown = after.iter().find(|(lb, _)| lb.window_id == b).and_then(|(lb, _)| lb.image.clone());
    println!("image shown in the second window: {shown:?}");
    assert_eq!(shown.as_deref(), Some(sha.as_str()));

    layout::flash_numbers(&chrome, &after).await;
    println!("numbers flashed");

    // The agents' browser tools: a web search read in a background tab, a page's text, a screenshot.
    let search = chrome.new_tab("https://html.duckduckgo.com/html/?q=best+buy+ps5", true, false).await.unwrap();
    let loaded = chrome.wait_loaded(&search, Duration::from_secs(12)).await;
    let results = chrome
        .evaluate_value(&search, "[...document.querySelectorAll('.result__title')].slice(0,3).map(e => e.innerText).join(' | ')")
        .await
        .unwrap();
    println!("search loaded {loaded}: {results}");
    println!("search page: {}", chrome.page_text(&search, 500).await.unwrap_or_default().replace('\n', " / "));
    let _ = chrome.close_tab(&search).await;
    let page = chrome.new_tab("https://example.com/", true, false).await.unwrap();
    chrome.wait_loaded(&page, Duration::from_secs(12)).await;
    let text = chrome.page_text(&page, 400).await.unwrap();
    println!("page text: {}", text.replace('\n', " / "));
    assert!(text.contains("Example Domain"));
    let _ = chrome.close_tab(&page).await;
    let first = &after[0].1.tabs[0].target_id;
    let png = tokio::time::timeout(Duration::from_secs(10), chrome.screenshot(first)).await.expect("screenshot in time").unwrap();
    println!("screenshot: {} bytes, png {}", png.len(), png.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(png.len() > 1000);

    println!("closing this test Chrome");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let _ = chrome.cdp.call("Browser.close", json!({}), None).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let _ = std::fs::remove_dir_all(&root);
}
