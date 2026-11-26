VERSION := 0.1.0
PELOADER_VERSION := 0.2.0
PREFIX  ?= /usr
DESTDIR ?=

.PHONY: all base gui seal sealinstall sealsettings install-base install-gui install-seal install-sealinstall install bundle dist clean

all: seal sealinstall sealsettings base gui

bundle:
	python3 tools/bundle_all_in_one.py

seal:
	@mkdir -p seal/target/release
	@if command -v cargo >/dev/null 2>&1; then \
		cd seal && cargo build --release --offline; \
	else \
		rustc --edition 2021 -O seal/src/main.rs -o seal/target/release/seal; \
	fi

sealinstall:
	@mkdir -p sealinstall/target/release
	@if command -v cargo >/dev/null 2>&1; then \
		cd sealinstall && cargo build --release --offline; \
	else \
		rustc --edition 2021 -O sealinstall/src/main.rs -o sealinstall/target/release/sealinstall; \
	fi

sealsettings:
	@mkdir -p sealsettings/target/release
	@if command -v cargo >/dev/null 2>&1; then \
		cd sealsettings && cargo build --release --offline; \
	else \
		rustc --edition 2021 -O sealsettings/src/main.rs -o sealsettings/target/release/seal-settings; \
	fi

base:
	@mkdir -p peloader/target/release
	@if command -v cargo >/dev/null 2>&1; then \
		cd peloader && cargo build --release --offline; \
	else \
		rustc --edition 2021 -O peloader/src/main.rs -o peloader/target/release/peloader; \
	fi

gui:
	@mkdir -p peloader-gui/target/release
	@if command -v cargo >/dev/null 2>&1; then \
		cd peloader-gui && cargo build --release --offline; \
	else \
		rustc --edition 2021 --crate-type cdylib -O -l X11 \
			peloader-gui/src/lib.rs -o peloader-gui/target/release/libpeloader_gui.so; \
	fi

install-seal: seal
	PREFIX="$(PREFIX)" DESTDIR="$(DESTDIR)" sh lfs-pkg/seal.lfs.sh

install-base: base
	PREFIX="$(PREFIX)" DESTDIR="$(DESTDIR)" sh lfs-pkg/peloader.lfs.sh

install-gui: gui
	PREFIX="$(PREFIX)" DESTDIR="$(DESTDIR)" sh lfs-pkg/peloader-gui.blfs.sh

install: install-seal install-base install-gui

dist:
	@rm -rf dist/stage && mkdir -p dist/stage/peloader-$(PELOADER_VERSION)/tools dist/stage/peloader-gui-$(VERSION)
	# Package 1: peloader (base LFS console package)
	cp -a peloader/Cargo.toml peloader/src dist/stage/peloader-$(PELOADER_VERSION)/
	cp -a lfs-pkg/peloader.lfs.sh lfs-pkg/peloader-binfmt.conf lfs-pkg/init.d dist/stage/peloader-$(PELOADER_VERSION)/
	cp -a tools/peloader-import-windows-dlls.sh dist/stage/peloader-$(PELOADER_VERSION)/tools/
	cp -a tests README.md dist/stage/peloader-$(PELOADER_VERSION)/
	tar -C dist/stage -cJf dist/peloader-$(PELOADER_VERSION).tar.xz peloader-$(PELOADER_VERSION)
	# Package 2: peloader-gui (BLFS graphical X11 package)
	cp -a peloader-gui/Cargo.toml peloader-gui/src dist/stage/peloader-gui-$(VERSION)/
	cp -a lfs-pkg/peloader-gui.blfs.sh lfs-pkg/peloader.desktop README.md dist/stage/peloader-gui-$(VERSION)/
	tar -C dist/stage -cJf dist/peloader-gui-$(VERSION).tar.xz peloader-gui-$(VERSION)
	# Package 3: rust-lfs (Rust-heavy LFS/BLFS userspace + kernel helper suite)
	cp -a rust-lfs dist/stage/rust-lfs-$(VERSION)
	tar -C dist/stage -cJf dist/rust-lfs-$(VERSION).tar.xz rust-lfs-$(VERSION)
	# Package 4: lfs-plasma (Automated LFS + dependencies-first KDE Plasma 6 suite)
	cp -a lfs-plasma dist/stage/lfs-plasma-$(VERSION)
	tar -C dist/stage -cJf dist/lfs-plasma-$(VERSION).tar.xz lfs-plasma-$(VERSION)
	# Package 5: seal (Zero-dependency Rust package manager for LFS)
	mkdir -p dist/stage/seal-$(VERSION)
	cp -a seal/Cargo.toml seal/src seal/recipes seal/README.md dist/stage/seal-$(VERSION)/
	cp -a lfs-pkg/seal.lfs.sh dist/stage/seal-$(VERSION)/
	tar -C dist/stage -cJf dist/seal-$(VERSION).tar.xz seal-$(VERSION)
	rm -rf dist/stage
	@ls -lh dist/*.tar.xz

clean:
	rm -rf seal/target peloader/target peloader-gui/target dist
