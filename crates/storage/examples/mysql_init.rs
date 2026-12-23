//! Creates or upgrades the Devspace schema in a MySQL database.
//!
//! The password is read from `DEVSPACE_MYSQL_PASSWORD`, not an argument, so it
//! does not show in the process list:
//! `cargo run -p devspace-storage --example mysql_init -- <host> <port> <user> <database>`

use devspace_storage::{connect_mysql, run_mysql_migrations, MysqlConfig};
use zeroize::Zeroizing;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [host, port, user, database] = args.as_slice() else {
        anyhow::bail!("usage: mysql_init <host> <port> <user> <database>");
    };
    let config = MysqlConfig {
        host: host.clone(),
        port: port.parse()?,
        user: user.clone(),
        password: Zeroizing::new(std::env::var("DEVSPACE_MYSQL_PASSWORD")?),
        database: database.clone(),
        // Plain connections only to this machine.
        require_tls: !matches!(host.as_str(), "127.0.0.1" | "::1" | "localhost"),
    };
    run_mysql_migrations(&mut connect_mysql(&config)?)?;
    println!("schema is up to date");
    Ok(())
}
