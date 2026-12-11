# Using YARM

Build and launch with `cargo run --locked`. Choose **Add account** on the welcome screen or open **Preferences** from the sidebar menu. Enter your homeserver, then choose **Sign in with browser (SSO)** or enter your username and password and choose **Sign in with password**. **Remember session** stores the Matrix session and the key for its encrypted SQLite store and search index in Secret Service. Clear the checkbox for a temporary session. Additional sign-ins add accounts to the same sidebar.

Password and Matrix SSO sign-ins request renewable access tokens when the homeserver supports them.

After sign-in, **Unlock encrypted history** asks for your saved Matrix recovery key or passphrase. You can choose **Later**. To return on an existing login, open **Preferences → Accounts**, select the account, and choose **Message history**. An encrypted room with missing keys also offers **Unlock history** above the conversation. When backup keys are available, the client downloads backed-up room keys and decrypts matching events. Accounts without recovery can set it up and save a new key. **Verify this device** starts a three-number comparison with another signed-in device.

**Sync this account** controls whether the client receives updates for the selected account. Turning it off hides that account’s rooms until it is turned back on. **Desktop notifications** controls alerts independently of syncing.

Use the three icons beside the sidebar menu to start a direct message, create a private encrypted room, or open a room ID, alias, or Matrix link. Choose the account that should act. The open/join picker lists joined rooms and searches the homeserver’s public directory. The DM picker suggests existing contacts and room members, and searches the user directory as you type. Select a result and confirm, or enter a Matrix address directly. Invitations appear as individual rooms in a group above the ordinary room list. Select one to accept or decline it. Open **Room details** to invite someone or leave the room.

In **Room details → Notifications**, choose **Account default**, **All messages**, **Mentions only**, or **Mute** separately for each account and room. **Mark unread** keeps the room flagged while you continue to view it. **Jump to first unread** uses the read receipt from when you opened the room. When the server has no receipt, the client uses the unread count and loaded history.

Type `@` followed by a member’s name or Matrix ID in the room composer and select a suggestion to insert an intentional mention. The recipient’s notification rules determine whether it alerts them.

With **Remember session** enabled, the client saves room and thread drafts, open tabs, and the reading position in an encrypted workspace file under that account. Temporary accounts keep these details in memory. On restart the room opens live and restores the reading position when the message is already loaded.

Web links open in your browser. Matrix room and event links open under the account that received the message. For a room you have yet to join, review the account and confirm. Click a reply excerpt to jump to the original message.

The sidebar shows rooms from every active account together. Each room names its account, and a dimmed row indicates an offline server. Opening a room adds a tab. Turn off **Use chat tabs** under **Appearance** to switch conversations using the sidebar or Ctrl+K. **Ctrl+Page Up** and **Ctrl+Page Down** switch tabs. **Ctrl+W** closes the current tab. On narrow windows, **Show rooms** opens the sidebar over the conversation. Drag the divider at the right edge of the room list to resize it. YARM remembers the width. Drag rooms between groups and use the pencil beside a group to rename or remove it. Removing a group returns its rooms to Ungrouped. Select a room to read and send messages. Opening a room loads the last three days in the background. Scrolling to the top loads older history. **Recent activity** puts unread conversations first within each group. Clicking a desktop notification opens the live room for the account that received it. Use **Ctrl+K** for room and local message search. Activate a message to reply, edit, react or open its thread alongside the conversation. Each thread has its own reply field. In the native installation, **Close** quits YARM. **Minimize to tray** in the title bar keeps syncing and hides the window. Choose **Open YARM** or **Quit YARM** from its panel icon. The tray uses the GNOME AppIndicator extension, Python GObject and the AyatanaAppIndicator3 typelib. LanguageTool is opt-in under **Grammar**. Its default endpoint is a user-managed service at `http://127.0.0.1:8081/v2/check`.

Under **Preferences → Appearance**, choose System, Light or Dark, change the font family and point size, or select **Use system font** to follow GNOME again. **Ctrl++** and **Ctrl+−** change size by one point. **Ctrl+=** and the numeric keypad also work.

In **Preferences → Appearance**, turn off **Show message bubbles** for a plain timeline, or enable **Compact mode** for tighter spacing and single-line room entries. Hover over a room to see its account. The two options work independently and are saved between sessions.

For LanguageTool Premium, open **Preferences → Composer → Grammar**, enable grammar checking, select **Use LanguageTool Premium**, enter your LanguageTool email and API key, then allow external draft checking. **Save to keyring** makes the credentials available after restart. **Forget credentials** removes them. Premium always uses LanguageTool’s official HTTPS endpoint. [LanguageTool API](https://languagetool.org/http-api/)

Ctrl-click sidebar conversations to toggle individual selections, or Shift-click to select a range. Drag any selected conversation onto a group, or between two rooms to position the selection together. A plain click opens a conversation.

You can also open the sidebar menu and choose **Move conversations to group…**. Check conversations across accounts, choose a destination (including **Ungrouped**) and click **Move**. You can search by name, account or room ID. Changing the search keeps your selections.

Drop a room on the upper or lower half of another room to place it before or after that room. Dragging selects manual ordering. Click any group heading, including **Ungrouped**, to collapse or expand it.

The composer supports Markdown headings, tables, lists, quotations, links and inline or fenced code. Add a language after the opening triple backticks (for example, `rust` or `python`) for syntax highlighting. Unknown languages and blocks over 8 KiB use plain monospace. Use the ellipsis beside a message to reply or edit in the composer, react with an emoji, or delete your own message. Hover over a reaction to see the Matrix IDs of everyone who used it. Click its count to add or remove your own reaction. Attachments have a highlighted card and a download button in both timeline styles. Under **Preferences → Composer**, choose whether sending jumps to the bottom and whether new messages always scroll a live chat. Historical views have compact controls in the room header for later messages and returning to live chat.

Choose **Import Element groups and order** in the room-list menu to copy synced favourites, low-priority rooms, custom room tags and joined spaces into YARM. The import fills rooms you have yet to arrange and enables manual order. Each room has one position in YARM, so a tag takes precedence over a space. Nested spaces appear as flat groups. Conversations without a synced tag or Space go into **People** for direct chats and **Rooms** for other conversations, in recent activity order. Element settings stored only on another device must be recreated locally.

In **Invite someone** or **Create a private room → Invite people (optional)**, search by display name, part of a Matrix ID, or server. Enter `#tag` to find known members of rooms with a matching Matrix room tag. Select a person from the results. When creating a room, use **Add to invitation list** to include several people before choosing **Create**.

Click an inline image to open its full-size viewer. Choose **Open thread** on a threaded message to read its conversation in the thread pane. Middle-click a chat tab to close it.

Use the eye at the top right of a message to see who has read through it. YARM checks receipts available in the loaded timeline, including later receipts in the same conversation. An empty list means no reader information is available.
