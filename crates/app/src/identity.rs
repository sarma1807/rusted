//! App identity, compiled in from app.properties. Never hardcode these values.

pub const COMPILE_NAME: &str = env!("APP_COMPILE_NAME");
pub const DISPLAY_NAME: &str = env!("APP_DISPLAY_NAME");
pub const VERSION: &str = env!("APP_VERSION");
pub const VERSION_DATE: &str = env!("APP_VERSION_DATE");
pub const AUTHOR: &str = env!("APP_AUTHOR");
pub const ID: &str = env!("APP_ID");
pub const URL: &str = env!("APP_URL");
