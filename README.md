# Native Matrix client feasibility build

Run `cargo run --locked` in a graphical session to open the native GtkSourceView composer with libspelling. Build prerequisites are stable Rust, a C/C++ toolchain, pkg-config, GTK4, GtkSourceView 5 and libspelling development files.

Run `cargo run --locked --example local_sync` with MATRIX_TEST_PORT, MATRIX_TEST_USER and MATRIX_TEST_PASSWORD set for a disposable loopback homeserver. It opens an in-memory session, performs one conventional sync, prints the joined room count and logs out. Set MATRIX_TEST_ROOM and MATRIX_TEST_EVENT together to build an event-focused timeline. MATRIX_TEST_QUERY requests the first page of local SDK search results. Coverage depends on indexed events.

The probes use released Matrix SDK and UI 0.20 and a temporary application ID. The SDK exposes encrypted on-disk indexing and defaults to in-memory indexing. Persistent sessions, indexing coverage, privacy lifecycle tests and the messaging window are pending.

Verified on CachyOS/GNOME Wayland with a temporary local Synapse account: conventional sync returned one joined room, search found the seeded message, and the focused timeline contained its event ID. The composer started successfully. Enchant reported no dictionaries on this host; interactive spelling requires a dictionary for the desired language (for example, hunspell-en_us).
