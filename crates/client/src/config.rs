use ripper_core::networking::Server;

// Baked into the binary at compile time from the build environment — never read
// from a file or looked up at runtime. Set ADDRESS/PASSWORD/TS_KEY before `cargo build`.
// const ADDRESS: &str = env!("ADDRESS");
// const PASSWORD: &str = env!("PASSWORD");
// const TS_KEY: &str = env!("TS_KEY");

// const REMOTE_DIR: &str = "/home/jellyfin/landing";

#[derive(Default)]
pub struct Config {
    pub server_address: String,
    pub server_port: u16,
    pub server_user: String,
    pub server_password: String,
    pub remote_dir: String,
    pub tailscale_auth_key: String,
}

impl Config {
    pub fn new(
        server_address: String,
        server_port: u16,
        server_user: String,
        server_password: String,
        remote_dir: String,
        tailscale_auth_key: String,
    ) -> Self {
        Self {
            server_address,
            server_port,
            server_user,
            server_password,
            remote_dir,
            tailscale_auth_key,
        }
    }

    pub fn server(&self) -> Server {
        Server::new(
            &self.server_address,
            &self.server_user,
            &self.server_password,
            self.server_port,
        )
    }
}
