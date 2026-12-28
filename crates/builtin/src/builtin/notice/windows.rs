// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::core::{HSTRING, w};

use crate::system::Com;
use crate::worker::{Out, spawn};

/// Windows shows notifications only from programs that it knows. The name is enough for that, and
/// the installer takes it away again.
const ID: &str = "org.usrutils.usrdeck";
const NAME: &str = "usrdeck";

pub fn show(title: &str, body: &str, out: &Out) {
    let (page, out) = (page(title, body), out.clone());
    spawn("notification", move || {
        let _com = Com::new();
        if let Err(error) = send(&page) {
            out.log(format!("The notification was not shown: {error}"));
        }
    });
}

fn send(page: &str) -> windows::core::Result<()> {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{ID}"));
    let name = HSTRING::from(NAME);
    let size = (name.len() as u32 + 1) * 2;
    // SAFETY: a text of Windows ends with a zero, and it lives longer than the call.
    let known = unsafe {
        let name = Some(name.as_ptr().cast());
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &key,
            w!("DisplayName"),
            REG_SZ.0,
            name,
            size,
        )
    };
    if known != ERROR_SUCCESS {
        return Err(known.into());
    }
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(page))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?;
    notifier.Show(&toast)
}

fn page(title: &str, body: &str) -> String {
    let (title, body) = (escaped(title), escaped(body));
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{title}</text><text>{body}</text>\
         </binding></visual><audio src=\"ms-winsoundevent:Notification.Reminder\"/></toast>"
    )
}

/// Without letters that are not allowed in XML at all.
fn escaped(text: &str) -> String {
    let mut safe = String::new();
    for letter in text.chars().filter(|letter| !letter.is_control()) {
        match letter {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            letter => safe.push(letter),
        }
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_cannot_break_the_page() {
        let page = page("Tea & <b>cake</b>\u{1}", "Now");
        assert!(page.contains("<text>Tea &amp; &lt;b&gt;cake&lt;/b&gt;</text><text>Now</text>"));
    }
}
