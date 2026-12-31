//! A release server built from parts on the public interface of drip-server-core.
mod bucket;
mod curl;
mod settings;
mod time;
pub use settings::{Settings, new};

fn random() -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(drip_engine::release::Name(bytes).to_string())
}

#[cfg(test)]
mod s3;
#[cfg(test)]
mod tests;
