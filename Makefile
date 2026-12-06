PREFIX ?= /usr/local
APP_ID = org.example.MatrixNativeDev

.PHONY: build test install install-user install-files
build:
	cargo build --release --locked --target-dir target

test:
	cargo fmt --check
	cargo check --locked --all-targets
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

install-user:
	$(MAKE) install PREFIX="$(HOME)/.local"

install: build
	$(MAKE) install-files

install-files:
	install -Dm644 LICENSE "$(DESTDIR)$(PREFIX)/share/licenses/$(APP_ID)/LICENSE"
	install -Dm755 target/release/matrix-native-dev "$(DESTDIR)$(PREFIX)/bin/matrix-native-dev"
	install -d "$(DESTDIR)$(PREFIX)/share/applications"
	sed -e 's|^Icon=$(APP_ID)$$|Icon=$(if $(filter /app /usr,$(PREFIX)),$(APP_ID),$(PREFIX)/share/icons/hicolor/256x256/apps/$(APP_ID).png)|' -e 's|^Exec=matrix-native-dev$$|Exec="$(PREFIX)/bin/matrix-native-dev"|' data/$(APP_ID).desktop > "$(DESTDIR)$(PREFIX)/share/applications/$(APP_ID).desktop"
	install -Dm644 data/$(APP_ID).png "$(DESTDIR)$(PREFIX)/share/icons/hicolor/256x256/apps/$(APP_ID).png"
	install -Dm644 icon.svg "$(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(APP_ID).svg"
	install -Dm644 data/$(APP_ID).metainfo.xml "$(DESTDIR)$(PREFIX)/share/metainfo/$(APP_ID).metainfo.xml"
	install -d "$(DESTDIR)$(PREFIX)/share/dbus-1/services"
	sed 's|/usr/bin/env matrix-native-dev|"$(PREFIX)/bin/matrix-native-dev"|' data/$(APP_ID).service > "$(DESTDIR)$(PREFIX)/share/dbus-1/services/$(APP_ID).service"
