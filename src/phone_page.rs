//! The QR code beside the recovery key, for saving it on a phone.
use super::{Installer, Message, Step};
use enzimos_key_page::{Page, Texts, Unavailable};
use iced::{Task, widget::qr_code};
use std::sync::Arc;

#[derive(Default)]
pub(crate) enum PhonePage {
    #[default]
    Closed,
    /// With the number of the start, so that a late page for an older key is dropped.
    Starting(u64),
    Open(Arc<Page>, qr_code::Data),
    /// The page ended by itself, after a phone sent the form, too many wrong codes or its time.
    Ended {
        sent: bool,
    },
    /// The key stands alone.
    Unavailable(Unavailable),
}

/// Runs blocking `work` on a thread that doesn't hold up closing the window.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (done, result) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || done.send(work()));
    result.await.ok()
}

impl Installer {
    /// Serves the page exactly while the recovery key is on screen.
    pub(super) fn follow_recovery_page(&mut self) -> Task<Message> {
        if !self.recovery_page
            || self.recovery_key_hidden()
            || self.step != Step::Encryption
            || self.recovery_key.is_empty()
        {
            self.phone_page = PhonePage::Closed;
            return Task::none();
        }
        if !matches!(self.phone_page, PhonePage::Closed) {
            return Task::none();
        }
        self.phone_starts += 1;
        let start = self.phone_starts;
        self.phone_page = PhonePage::Starting(start);
        if self.demo {
            return self.phone_page_started(start, Ok(Arc::new(Page::example())));
        }
        let (texts, key) = (self.phone_texts(), self.recovery_key.clone());
        Task::perform(
            blocking(move || {
                let program = std::env::current_exe().map_err(Unavailable::from)?;
                Page::start(&program, &texts, &key).map(Arc::new)
            }),
            move |page| {
                Message::PhonePageStarted(start, page.unwrap_or(Err(Unavailable::Unreachable)))
            },
        )
    }

    pub(super) fn phone_page_started(
        &mut self,
        start: u64,
        page: Result<Arc<Page>, Unavailable>,
    ) -> Task<Message> {
        if !matches!(self.phone_page, PhonePage::Starting(current) if current == start) {
            return Task::none();
        }
        let started = page.and_then(|page| {
            let code = qr_code::Data::new(page.link()).map_err(|_| Unavailable::Unreachable)?;
            Ok((page, code))
        });
        let (page, code) = match started {
            Ok(started) => started,
            Err(why) => {
                self.phone_page = PhonePage::Unavailable(why);
                return Task::none();
            }
        };
        let end = page.end();
        let ended = Arc::downgrade(&page);
        self.phone_page = PhonePage::Open(page, code);
        if self.demo {
            return Task::none();
        }
        Task::perform(blocking(end), move |sent| {
            Message::PhonePageEnded(ended.clone(), sent.unwrap_or(false))
        })
    }

    pub(super) fn phone_page_ended(&mut self, ended: &std::sync::Weak<Page>, sent: bool) {
        if let PhonePage::Open(page, _) = &self.phone_page
            && std::ptr::eq(Arc::as_ptr(page), ended.as_ptr())
        {
            self.phone_page = PhonePage::Ended { sent };
        }
    }

    /// The name of the entry on the phone.
    pub(crate) fn phone_name(&self) -> String {
        ["enzimOS", &self.host, &self.recovery_label]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn phone_texts(&self) -> Texts {
        let text = |key| self.tr(key).to_owned();
        Texts {
            lang: self.localizer.locale().to_string(),
            enter_code: text("Enter the code from your computer"),
            next: text("Continue"),
            wrong_code: text("That code isn’t right."),
            scan_again: text("Scan the QR code on your computer again."),
            title: text("Recovery key"),
            intro: text("It opens your computer’s disk if you forget the passphrase."),
            name_label: text("Name"),
            name: self.phone_name(),
            key_label: text("Recovery key"),
            button: text("Save to passwords"),
            sent: text("Check that your phone saved it."),
        }
    }
}
