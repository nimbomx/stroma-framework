//! Checks what arrives: collects every bad field, then answers one 422.

use crate::{FieldError, Problem};

/// Collects the errors of one request.
#[derive(Debug, Default)]
pub struct Validator {
    errors: Vec<FieldError>,
}

impl Validator {
    /// Without errors yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an error on `field` unless `ok`.
    pub fn check(&mut self, field: &str, ok: bool, message: impl Into<String>) -> &mut Self {
        if !ok {
            self.errors.push(FieldError { field: field.into(), message: message.into() });
        }
        self
    }

    /// `value` must hold something other than spaces, and at most `max` characters.
    pub fn text(&mut self, field: &str, value: &str, max: usize) -> &mut Self {
        self.check(field, !value.trim().is_empty(), "es obligatorio");
        self.check(field, value.chars().count() <= max, format!("admite hasta {max} caracteres"))
    }

    /// Fails with a 422 that lists every error, or does nothing when there are none.
    pub fn finish(self) -> Result<(), Problem> {
        if self.errors.is_empty() { Ok(()) } else { Err(Problem::fields(self.errors)) }
    }
}

/// The rules of what arrives. Implement it, and every route and tool that receives this type checks it before your code runs.
pub trait Validate {
    /// Writes in `v` what is wrong.
    fn validate(&self, v: &mut Validator);

    /// The same check, by hand.
    fn check(&self) -> Result<(), Problem> {
        let mut v = Validator::new();
        self.validate(&mut v);
        v.finish()
    }
}

/// Finds at compile time whether a type has rules.
#[doc(hidden)]
pub mod probe {
    use super::*;

    pub struct Probe<'a, T>(pub &'a T);
    pub trait ViaCheck {
        fn probe(&self) -> Result<(), Problem>;
    }
    impl<T: Validate> ViaCheck for Probe<'_, T> {
        fn probe(&self) -> Result<(), Problem> {
            self.0.check()
        }
    }
    pub trait ViaNone {
        fn probe(&self) -> Result<(), Problem>;
    }
    impl<T> ViaNone for &Probe<'_, T> {
        fn probe(&self) -> Result<(), Problem> {
            Ok(())
        }
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! __check {
    ($x:ident) => {{
        #[allow(unused_imports)]
        use $crate::__::{ViaCheck as _, ViaNone as _};
        if let Err(e) = (&$crate::__::Probe(&$x)).probe() {
            return $crate::axum::response::IntoResponse::into_response(e);
        }
    }};
}

/// The rules of what came in a form, kept with what the person wrote.
#[doc(hidden)]
#[macro_export]
macro_rules! __check_sent {
    ($x:ident, $t:ty) => {{
        #[allow(unused_imports)]
        use $crate::__::{ViaCheck as _, ViaNone as _};
        $x.checked(|x: &$t| (&$crate::__::Probe(x)).probe())
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __check_tool {
    ($x:ident) => {{
        #[allow(unused_imports)]
        use $crate::__::{ViaCheck as _, ViaNone as _};
        (&$crate::__::Probe(&$x)).probe()?;
    }};
}
