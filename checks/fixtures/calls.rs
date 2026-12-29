use std::path::Path;

fn main() {
    let _ = wgpu::Device.limits();
    let _ = std::env::args().count();
    let path = Path::new("scenes");
    let _ = path.to_str().map(str::len);
    println!("{}", path.display());
    let _ = "1".parse::<u8>().map_err(|cause| cause.to_string());
}

#[cfg(feature = "invalid-calls")]
pub mod invalid {
    use std::ffi::OsStr;
    use std::path::Path;

    pub fn graphics(adapter: &wgpu::Adapter, surface: &wgpu::Surface) {
        let device = adapter.request_device(); // reject clippy::disallowed_methods
        device.poll(); // reject clippy::disallowed_methods
        surface.configure(&device); // reject clippy::disallowed_methods
        surface.get_current_texture(); // reject clippy::disallowed_methods
    }
    pub fn settings() -> bool {
        let named = std::env::var("ENG_GPU_ADAPTER").is_ok(); // reject clippy::disallowed_methods
        named && std::env::var_os("ENG_GPU_ADAPTER").is_some() // reject clippy::disallowed_methods
    }
    pub fn every_setting() -> usize {
        let named = std::env::vars().count(); // reject clippy::disallowed_methods
        named + std::env::vars_os().count() // reject clippy::disallowed_methods
    }
    pub fn names(path: &Path, name: &OsStr) -> usize {
        let path = path.to_string_lossy(); // reject clippy::disallowed_methods
        let name = name.to_string_lossy(); // reject clippy::disallowed_methods
        path.len() + name.len()
    }
    pub fn cause(text: &str) -> Result<u8, &'static str> {
        text.parse::<u8>().map_err(|_| "not a number") // reject clippy::map_err_ignore
    }
}
