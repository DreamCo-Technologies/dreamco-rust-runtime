CARGO ?= cargo
.PHONY: build test lint re clean

build:
	$(CARGO) build --all-targets

test: build
	$(CARGO) test --all-targets

lint:
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --all-targets -- -D warnings

re: build
	@command -v rustfilt >/dev/null || { echo "rustfilt is required; install with: cargo install rustfilt" >&2; exit 1; }
	@mkdir -p target/re
	$(CARGO) rustc --lib -- --emit=llvm-ir=target/re/dreamco_rust_runtime.ll,obj=target/re/dreamco_rust_runtime.o
	nm target/re/dreamco_rust_runtime.o | rustfilt > target/re/symbols.demangled.txt
	@test -s target/re/dreamco_rust_runtime.ll -a -s target/re/dreamco_rust_runtime.o || { echo "Rust LLVM IR or object artifact is missing or empty." >&2; exit 1; }
	@test -s target/re/symbols.demangled.txt || { echo "No Rust symbol output was generated." >&2; exit 1; }
	@echo "LLVM IR and demangled symbols written to target/re/"

clean:
	$(CARGO) clean
