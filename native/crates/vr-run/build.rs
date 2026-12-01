// Names the target this binary is built for: the launcher looks for kept builds under native/dist/<target>/.
fn main() { println!("cargo:rustc-env=VR_TARGET={}", std::env::var("TARGET").unwrap_or_default()); }
