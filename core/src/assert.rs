#[macro_export]
macro_rules! assert_match {
    ($expression:expr, $(|)? $( $pattern:pat_param )|+ $( if $guard: expr )? $(,)?) => {
        match $expression {
            $( $pattern )|+ $( if $guard )? => {}
            ref err => panic!("assertion failed: `{:?}` does not match `{}`", err, stringify!($( $pattern )|+ $( if $guard )?)),
        }
    };
    ($expression:expr, $(|)? $( $pattern:pat_param )|+ $( if $guard: expr )?, $($arg:tt)+) => {
        match $expression {
            $( $pattern )|+ $( if $guard )? => {}
            ref err => panic!($($arg)+),
        }
    };
}
