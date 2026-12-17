CARGO ?= cargo
TARGET_DIR ?= $(shell $(CARGO) metadata --no-deps --format-version=1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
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
	$(CARGO) rustc --lib -- --emit=llvm-ir
	@find $(TARGET_DIR)/debug/deps -maxdepth 1 -type f -name 'libdreamco_rust_runtime-*.rlib' -print0 | xargs -0 -r nm | rustfilt > target/re/symbols.demangled.txt
	@find $(TARGET_DIR)/debug/deps -maxdepth 1 -type f -name '*.ll' -exec cp {} target/re/ \;
	@test -n "$$(find target/re -maxdepth 1 -type f -name '*.ll' -size +0c -print -quit)" || { echo "No non-empty LLVM IR artifact was generated." >&2; exit 1; }
	@test -s target/re/symbols.demangled.txt || { echo "No Rust symbol output was generated." >&2; exit 1; }
	@echo "LLVM IR and demangled symbols written to target/re/"

clean:
	$(CARGO) clean
