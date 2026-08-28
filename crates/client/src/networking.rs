use env_file;
use std::io::{Read, Write};

struct  Connection {
    addr: String,
    auth_key: String,
}

impl Connection {
    fn new() -> Connection {
        Connection {
            addr : env_file::read("ADRESS").unwrap_or("default_key".to_string()),
            auth_key : env_file::read("AUTH_KEY").unwrap_or("default_key".to_string()),
        }
    }
}

fn start_connection(conn: Connection) {

}

fn stop_connection(){

}

async fn check_connection() {

}

async fn send_data(){

}