fn main() {
  // The brain helper's file name carries the target (e.g. deskmind-brain-x86_64-apple-darwin).
  println!("cargo:rustc-env=DESKMIND_TARGET={}", std::env::var("TARGET").unwrap_or_default());
  tauri_build::build()
}
