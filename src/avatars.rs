use crate::{backend::Failure, media, timeline_view};
use gtk::{gdk, glib, prelude::*};
use matrix_sdk::{
    Client,
    media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings},
    ruma::{OwnedMxcUri, events::room::MediaSource},
};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};
use tokio::{runtime::Runtime, sync::Semaphore};

type Cached = (String, OwnedMxcUri, gdk::MemoryTexture);

#[derive(Clone)]
pub(crate) struct Avatars {
    runtime: Arc<Runtime>,
    slots: Arc<Semaphore>,
    cache: Rc<RefCell<VecDeque<Cached>>>,
}

impl Avatars {
    pub fn new(runtime: Arc<Runtime>) -> Self {
        Self {
            runtime,
            slots: Arc::new(Semaphore::new(3)),
            cache: Default::default(),
        }
    }

    pub fn forget(&self, account: &str) {
        self.cache
            .borrow_mut()
            .retain(|(owner, _, _)| owner != account);
    }

    pub fn bind(
        &self,
        avatar: &adw::Avatar,
        client: Client,
        uri: Option<OwnedMxcUri>,
        current: impl Fn() -> bool + 'static,
    ) {
        let (Some(uri), Some(owner)) = (uri, client.user_id().map(ToString::to_string)) else {
            avatar.set_custom_image(gdk::Paintable::NONE);
            return;
        };
        if let Some((_, _, texture)) = self
            .cache
            .borrow()
            .iter()
            .find(|(a, u, _)| *a == owner && *u == uri)
        {
            avatar.set_custom_image(Some(texture));
            return;
        }
        avatar.set_custom_image(gdk::Paintable::NONE);
        let loader = self.clone();
        let weak = avatar.downgrade();
        glib::spawn_future_local(async move {
            let Ok(_permit) = loader.slots.acquire().await else {
                return;
            };
            if weak.upgrade().is_none() || !current() {
                return;
            }
            let source = MediaSource::Plain(uri.clone());
            let task = loader.runtime.spawn(async move {
                let request = MediaRequestParameters {
                    source,
                    format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(
                        64u32.into(),
                        64u32.into(),
                    )),
                };
                let data = media::download(&client, &request).await?;
                tokio::task::spawn_blocking(move || timeline_view::decode(data, 64)).await?
            });
            let result: Result<Result<_, Failure>, _> = task.await;
            if let Ok(Ok(pixels)) = result
                && let Some(avatar) = weak.upgrade()
                && current()
            {
                let texture = timeline_view::texture(pixels);
                avatar.set_custom_image(Some(&texture));
                let mut cache = loader.cache.borrow_mut();
                cache.push_front((owner, uri, texture));
                cache.truncate(128);
            }
        });
    }
}
