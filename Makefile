PREFIX ?= /usr/local
APP_ID = org.example.MatrixNativeDev

.PHONY: build test install install-user
build:
	cargo build --release --locked

test:
	cargo fmt --check
	cargo check --locked --all-targets
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

install-user:
	$(MAKE) install PREFIX="$(HOME)/.local"

install: build
	install -Dm755 target/release/matrix-native-dev "$(DESTDIR)$(PREFIX)/bin/matrix-native-dev"
	install -d "$(DESTDIR)$(PREFIX)/share/applications"
	sed 's|^Exec=matrix-native-dev$$|Exec="$(PREFIX)/bin/matrix-native-dev"|' data/$(APP_ID).desktop > "$(DESTDIR)$(PREFIX)/share/applications/$(APP_ID).desktop"
	install -Dm644 data/$(APP_ID).svg "$(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg"
	install -Dm644 data/$(APP_ID).metainfo.xml "$(DESTDIR)$(PREFIX)/share/metainfo/$(APP_ID).metainfo.xml"
	install -d "$(DESTDIR)$(PREFIX)/share/dbus-1/services"
	sed 's|/usr/bin/env matrix-native-dev|$(PREFIX)/bin/matrix-native-dev|' data/$(APP_ID).service > "$(DESTDIR)$(PREFIX)/share/dbus-1/services/$(APP_ID).service"
