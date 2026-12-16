use super::{
    State,
    backend::{Failure, room_name},
};
use gtk::{gdk, gio, glib, prelude::*};
use matrix_sdk::{Room, attachment::AttachmentConfig};
use std::{cell::RefCell, io::Read, path::PathBuf, rc::Rc, sync::Arc};
use tokio::runtime::Runtime;

const LIMIT: usize = 32 * 1024 * 1024;

enum Upload {
    File(PathBuf),
    Clipboard(Vec<u8>),
}
impl Upload {
    fn name(&self) -> String {
        match self {
            Self::File(p) => p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Self::Clipboard(_) => "clipboard.png".into(),
        }
    }
    fn read(self) -> Result<Vec<u8>, Failure> {
        match self {
            Self::Clipboard(data) => Ok(data),
            Self::File(path) => {
                let f = std::fs::File::open(path)?;
                if !f.metadata()?.is_file() {
                    return Err("Choose a regular file".into());
                }
                let mut data = Vec::new();
                f.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
                if data.len() > LIMIT {
                    return Err("Attachment exceeds the 32 MiB limit".into());
                }
                Ok(data)
            }
        }
    }
}

#[allow(
    deprecated,
    reason = "GTK Dialog supports the editable attachment caption"
)]
fn confirm(
    room: Room,
    files: Vec<Upload>,
    window: &gtk::ApplicationWindow,
    status: gtk::Label,
    runtime: Arc<Runtime>,
) {
    if files.is_empty() {
        return;
    }
    let names = files
        .iter()
        .map(Upload::name)
        .collect::<Vec<_>>()
        .join("\n");
    let dialog = gtk::Dialog::builder()
        .transient_for(window)
        .modal(true)
        .title(format!("Send to {}", room_name(&room)))
        .build();
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    let send = dialog.add_button("Send", gtk::ResponseType::Accept);
    send.add_css_class("suggested-action");
    dialog.set_default_response(gtk::ResponseType::Accept);
    let body = dialog.content_area();
    body.set_spacing(12);
    body.set_margin_start(18);
    body.set_margin_end(18);
    body.set_margin_top(12);
    body.set_margin_bottom(16);
    let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    card.add_css_class("upload-card");
    card.append(
        &gtk::Image::builder()
            .icon_name("document-send-symbolic")
            .pixel_size(28)
            .build(),
    );
    card.append(
        &gtk::Label::builder()
            .label(&names)
            .xalign(0.)
            .wrap(true)
            .max_width_chars(40)
            .build(),
    );
    body.append(&card);
    let caption = gtk::Entry::builder()
        .placeholder_text("Optional caption")
        .build();
    caption.set_activates_default(true);
    body.append(&caption);
    let parent = window.clone();
    glib::spawn_future_local(async move {
        let response = dialog.run_future().await;
        dialog.close();
        if response != gtk::ResponseType::Accept {
            return;
        }
        let caption = caption.text().to_string();
        let progress = gtk::ProgressBar::new();
        progress.set_show_text(true);
        let cancel = gtk::Button::with_label("Cancel upload");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.append(&progress);
        content.append(&cancel);
        let progress_window = gtk::Window::builder()
            .title("Upload progress")
            .transient_for(&parent)
            .child(&content)
            .build();
        progress_window.present();
        let current = Rc::new(RefCell::new(None::<tokio::task::AbortHandle>));
        let stop = glib::clone!(
            #[strong]
            current,
            move || {
                if let Some(handle) = current.borrow().as_ref() {
                    handle.abort();
                }
            }
        );
        cancel.connect_clicked({
            let stop = stop.clone();
            move |_| stop()
        });
        progress_window.connect_close_request(move |_| {
            stop();
            glib::Propagation::Proceed
        });

        for file in files {
            let name = file.name();
            status.set_text(&format!("Uploading {name}…"));
            let room = room.clone();
            let caption = caption.clone();
            let observable =
                eyeball::SharedObservable::new(matrix_sdk::TransmissionProgress::default());
            let mut updates = observable.subscribe();
            progress.set_fraction(0.);
            progress.set_text(Some(&name));
            let pulse = glib::spawn_future_local(glib::clone!(
                #[strong]
                progress,
                async move {
                    while let Some(p) = updates.next().await {
                        if p.total > 0 {
                            progress.set_fraction((p.current as f64 / p.total as f64).min(1.));
                        }
                    }
                }
            ));
            let task = runtime.spawn(async move {
                let data = tokio::task::spawn_blocking(move || file.read()).await??;
                let (content_type, _) =
                    gio::content_type_guess(Some(&name), Some(&data[..data.len().min(4096)]));
                let mime = gio::content_type_get_mime_type(&content_type)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(mime::APPLICATION_OCTET_STREAM);
                let config = AttachmentConfig::new().caption((!caption.is_empty()).then(|| {
                    matrix_sdk::ruma::events::room::message::TextMessageEventContent::plain(caption)
                }));
                room.send_attachment(name, &mime, data, config)
                    .with_send_progress_observable(observable)
                    .await?;
                Ok::<_, Failure>(())
            });
            *current.borrow_mut() = Some(task.abort_handle());
            let result = task.await;
            pulse.abort();
            current.borrow_mut().take();
            match result {
                Ok(Ok(())) => status.set_text("Attachment sent"),
                Ok(Err(e)) => {
                    status.set_text(&e.to_string());
                    break;
                }
                Err(e) if e.is_cancelled() => {
                    status.set_text("Upload cancelled");
                    break;
                }
                Err(e) => {
                    status.set_text(&e.to_string());
                    break;
                }
            }
        }
        progress_window.close();
    });
}

pub fn install(
    window: &gtk::ApplicationWindow,
    composer: &sourceview5::View,
    container: &gtk::Box,
    state: Rc<RefCell<State>>,
    runtime: Arc<Runtime>,
    status: &gtk::Label,
) {
    let submit = Rc::new(glib::clone!(
        #[weak]
        window,
        #[strong]
        status,
        move |files| {
            let room = state.borrow().selected.as_ref().map(|(_, r)| r.clone());
            if let Some(room) = room {
                confirm(room, files, &window, status.clone(), runtime.clone());
            } else {
                status.set_text("Select a room first");
            }
        }
    ));
    let attach = gtk::Button::builder()
        .icon_name("mail-attachment-symbolic")
        .tooltip_text("Attach files")
        .valign(gtk::Align::Center)
        .build();
    attach.add_css_class("flat");
    container.prepend(&attach);
    attach.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        submit,
        move |_| {
            glib::spawn_future_local(glib::clone!(
                #[strong]
                window,
                #[strong]
                submit,
                async move {
                    if let Ok(files) = gtk::FileDialog::new()
                        .open_multiple_future(Some(&window))
                        .await
                    {
                        submit(
                            files
                                .iter::<gio::File>()
                                .filter_map(|f| f.ok()?.path().map(Upload::File))
                                .collect(),
                        );
                    }
                }
            ));
        }
    ));
    let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    drop.connect_drop(glib::clone!(
        #[strong]
        submit,
        move |_, value, _, _| {
            if let Ok(files) = value.get::<gdk::FileList>() {
                submit(
                    files
                        .files()
                        .iter()
                        .filter_map(|f| f.path().map(Upload::File))
                        .collect(),
                );
                return true;
            }
            false
        }
    ));
    window.add_controller(drop);
    composer.connect_paste_clipboard(glib::clone!(
        #[strong]
        status,
        move |view| {
            let clipboard = view.clipboard();
            if !clipboard
                .formats()
                .contains_type(gdk::Texture::static_type())
            {
                return;
            }
            view.stop_signal_emission_by_name("paste-clipboard");
            glib::spawn_future_local(glib::clone!(
                #[strong]
                submit,
                #[strong]
                status,
                async move {
                    match clipboard.read_texture_future().await {
                        Ok(Some(t))
                            if i64::from(t.width()) * i64::from(t.height()) <= 8_000_000 =>
                        {
                            let bytes = t.save_to_png_bytes();
                            if bytes.len() <= LIMIT {
                                submit(vec![Upload::Clipboard(bytes.to_vec())]);
                            } else {
                                status.set_text("Pasted image exceeds the upload limit");
                            }
                        }
                        Ok(_) => status.set_text("Pasted image is unavailable or too large"),
                        Err(e) => status.set_text(&e.to_string()),
                    }
                }
            ));
        }
    ));
}

/// Read the response in bounded chunks. The SDK's convenience downloader collects the entire body.
pub async fn download(
    client: &matrix_sdk::Client,
    request: &matrix_sdk::media::MediaRequestParameters,
) -> Result<Vec<u8>, Failure> {
    use matrix_sdk::{
        media::MediaFormat,
        ruma::{
            api::{Metadata, client::authenticated_media},
            events::room::MediaSource,
        },
    };
    let (uri, encrypted) = match &request.source {
        MediaSource::Plain(uri) => (uri, None),
        MediaSource::Encrypted(file) => (&file.url, Some(file.clone())),
    };
    let (server, media_id) = uri.parts()?;
    let versions = client.supported_versions().await?;
    let authenticated =
        authenticated_media::get_content::v1::Request::PATH_BUILDER.is_supported(&versions);
    let mut url = client.homeserver();
    let thumbnail = matches!(request.format, MediaFormat::Thumbnail(_)) && encrypted.is_none();
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| "Invalid homeserver URL")?;
        path.pop_if_empty();
        if authenticated {
            path.extend(["_matrix", "client", "v1", "media"]);
        } else {
            path.extend(["_matrix", "media", "v3"]);
        }
        path.extend([
            if thumbnail { "thumbnail" } else { "download" },
            server.as_str(),
            media_id,
        ]);
    }
    if thumbnail && let MediaFormat::Thumbnail(settings) = &request.format {
        url.query_pairs_mut()
            .append_pair("width", &settings.width.to_string())
            .append_pair("height", &settings.height.to_string())
            .append_pair("method", "scale");
    }
    let mut get = client
        .http_client()
        .raw()
        .get(url)
        .timeout(std::time::Duration::from_secs(40));
    if authenticated {
        get = get.bearer_auth(client.access_token().ok_or("Session unavailable")?);
    }
    let mut response = get.send().await?.error_for_status()?;
    if response.content_length().is_some_and(|n| n > LIMIT as u64) {
        return Err("Download exceeds 32 MiB".into());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > LIMIT - data.len() {
            return Err("Download exceeds 32 MiB".into());
        }
        data.extend_from_slice(&chunk);
    }
    if let Some(file) = encrypted {
        return tokio::task::spawn_blocking(move || {
            let mut cursor = std::io::Cursor::new(data);
            let mut reader =
                matrix_sdk_crypto::AttachmentDecryptor::new(&mut cursor, (*file).into())?;
            let mut result = Vec::new();
            reader.read_to_end(&mut result)?;
            Ok(result)
        })
        .await?;
    }
    Ok(data)
}
