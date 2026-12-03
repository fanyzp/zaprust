//! Build script for the core crate.
//!
//! Declares the custom `whatsheaven_perf_bench` cfg so the compiler
//! knows it is a legitimate configuration name. The cfg is set
//! only by the documented perf_search_bench invocation (via
//! RUSTFLAGS) and, together with the perf-bench feature, gates
//! the bench harness's counting allocator. Without this
//! declaration the cfg would trigger unexpected-cfg warnings
//! under -D warnings.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(whatsheaven_perf_bench)");
}
