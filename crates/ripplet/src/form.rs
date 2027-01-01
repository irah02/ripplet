//! Form validation, like React Hook Form / Formik, but with signals.
//!
//! Errors are derived values: they update as the user types, and they show
//! once a field was edited or the form was submitted.
//!
//! ```no_run
//! # use ripplet::prelude::*;
//! # fn sign_up(_email: String, _password: String) {}
//! # fn main() {
//! component(|| {
//!     let form = form();
//!     let email = form.field(signal(String::new()), [rules::required("Enter your email"), rules::email()]);
//!     let password = form.field(signal(String::new()), [rules::min_len(8, "At least 8 characters")]);
//!     move |_, _| {
//!         ui::column()
//!             .child(field("Email", text_input(email.value), email.error()))
//!             .child(field("Password", text_input(password.value).password(), password.error()))
//!             .child(ui::button("go", "Sign up", Variant::Primary)
//!                 .on_click(move |_, _, _| form.submit(|| sign_up(email.get(), password.get()))))
//!     }
//! });
//! # }
//! ```

use std::rc::Rc;

use gpui::SharedString;
use ripplet_reactive::{Memo, NodeId, Signal, derived, signal, untrack, watch};

/// A validation rule: `None` if valid, otherwise the message to show.
pub type Rule<T> = Rc<dyn Fn(&T) -> Option<SharedString>>;

/// A form: tracks its fields' validity and whether submit was attempted. `Copy`.
pub struct Form {
    errors: Signal<Vec<Memo<Option<SharedString>>>>,
    submitted: Signal<bool>,
    /// Each field's `touched`, for [`Form::reset`].
    touched: Signal<Vec<Signal<bool>>>,
    /// The signals the fields edit, to find their controls.
    values: Signal<Vec<NodeId>>,
}
impl Clone for Form {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for Form {}

/// Creates a [`Form`] (in setup).
pub fn form() -> Form {
    Form {
        errors: signal(Vec::new()),
        submitted: signal(false),
        touched: signal(Vec::new()),
        values: signal(Vec::new()),
    }
}

/// A validated field: its value signal plus derived error state. `Copy`.
pub struct Field<T: 'static> {
    /// Bind this to a control: `text_input(field.value)`.
    pub value: Signal<T>,
    error: Memo<Option<SharedString>>,
    touched: Signal<bool>,
    submitted: Signal<bool>,
}
impl<T> Clone for Field<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Field<T> {}

impl Form {
    /// Registers a field with its rules (checked in order; first failure wins).
    pub fn field<T: Clone + PartialEq + 'static>(
        &self,
        value: Signal<T>,
        rules: impl IntoIterator<Item = Rule<T>>,
    ) -> Field<T> {
        let rules: Vec<Rule<T>> = rules.into_iter().collect();
        let error = derived(move || value.with(|v| rules.iter().find_map(|rule| rule(v))));
        let touched = signal(false);
        // Edited at least once -> show errors from now on.
        watch(move || value.get(), move |_, _| touched.set(true), false);
        untrack(|| {
            self.errors.update(|e| e.push(error));
            self.touched.update(|t| t.push(touched));
            self.values.update(|v| v.push(value.node_id()));
        });
        Field { value, error, touched, submitted: self.submitted }
    }

    /// `true` when every field passes its rules (tracked).
    pub fn is_valid(&self) -> bool {
        self.errors.with(|errors| errors.iter().all(|e| e.with(Option::is_none)))
    }

    /// Runs `on_valid` if the form is valid; otherwise reveals every error
    /// and, if the first invalid field is a text field, moves the keyboard to it.
    pub fn submit(&self, on_valid: impl FnOnce()) {
        self.submitted.set(true);
        if untrack(|| self.is_valid()) {
            on_valid();
            return;
        }
        let first = untrack(|| {
            let invalid = self.errors.with(|errors| errors.iter().position(|e| e.with(Option::is_some)));
            invalid.and_then(|i| self.values.with(|v| v.get(i).copied()))
        });
        if let Some(value) = first {
            crate::focus::focus_editor(value);
        }
    }

    /// Hides errors again (e.g. after a successful submit and clearing the fields).
    pub fn reset(&self) {
        self.submitted.set(false);
        let all = untrack(|| self.touched.get());
        for touched in &all {
            touched.set(false);
        }
        // Fields cleared in the same batch count as edited only after it.
        crate::scheduler::with_app_later(move |_| {
            for touched in all.iter().filter(|t| t.is_alive()) {
                touched.set(false);
            }
        });
    }

    /// Whether submit was attempted (tracked).
    pub fn was_submitted(&self) -> bool {
        self.submitted.get()
    }
}

impl<T: Clone + 'static> Field<T> {
    /// The field's current value (tracked).
    pub fn get(&self) -> T {
        self.value.get()
    }

    /// The message to display: the current error, once the field was edited
    /// or the form submitted (tracked).
    pub fn error(&self) -> Option<SharedString> {
        if self.touched.get() || self.submitted.get() { self.error.get() } else { None }
    }

    /// The current error regardless of touched state (tracked).
    pub fn raw_error(&self) -> Option<SharedString> {
        self.error.get()
    }

    /// `true` when every rule passes (tracked), whether or not the field was edited.
    pub fn is_valid(&self) -> bool {
        self.error.with(Option::is_none)
    }
}

/// Common rules. Write your own with [`rules::custom`].
pub mod rules {
    use super::*;

    /// A rule that fails with the message `check` returns.
    pub fn custom<T: 'static>(check: impl Fn(&T) -> Option<SharedString> + 'static) -> Rule<T> {
        Rc::new(check)
    }

    /// Not empty after trimming.
    pub fn required(message: impl Into<SharedString>) -> Rule<String> {
        let message = message.into();
        custom(move |v: &String| v.trim().is_empty().then(|| message.clone()))
    }

    /// Fails with `message` when the text has fewer than `n` characters.
    pub fn min_len(n: usize, message: impl Into<SharedString>) -> Rule<String> {
        let message = message.into();
        custom(move |v: &String| (v.chars().count() < n).then(|| message.clone()))
    }

    /// Fails with `message` when the text has more than `n` characters.
    pub fn max_len(n: usize, message: impl Into<SharedString>) -> Rule<String> {
        let message = message.into();
        custom(move |v: &String| (v.chars().count() > n).then(|| message.clone()))
    }

    /// A plausible email address (something@something.tld). Empty passes;
    /// combine with [`required`].
    pub fn email() -> Rule<String> {
        custom(|v: &String| {
            let v = v.trim();
            if v.is_empty() {
                return None;
            }
            let ok = v.split_once('@').is_some_and(|(user, domain)| {
                !user.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
            }) && !v.contains(char::is_whitespace);
            (!ok).then(|| crate::i18n::tr("Enter a valid email address"))
        })
    }

    /// Must be `true` (e.g. "accept the terms").
    pub fn checked(message: impl Into<SharedString>) -> Rule<bool> {
        let message = message.into();
        custom(move |v: &bool| (!v).then(|| message.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripplet_reactive::Root;

    #[test]
    fn errors_show_after_edit_or_submit_and_gate_submission() {
        let (_root, (form, email, name)) = Root::new(|| {
            let form = form();
            let email = form.field(signal(String::new()), [rules::required("Required"), rules::email()]);
            let name = form.field(signal(String::new()), [rules::min_len(2, "Too short")]);
            (form, email, name)
        });
        assert!(!form.is_valid());
        assert_eq!(email.error(), None, "untouched fields stay quiet");

        email.value.set("nope".into());
        assert_eq!(email.error().as_deref(), Some("Enter a valid email address"));
        assert_eq!(name.error(), None);

        let mut sent = false;
        form.submit(|| sent = true);
        assert!(!sent);
        assert_eq!(name.error().as_deref(), Some("Too short"), "submit reveals all errors");

        email.value.set("ada@example.com".into());
        name.value.set("Ada".into());
        assert!(form.is_valid());
        form.submit(|| sent = true);
        assert!(sent);
    }
}
