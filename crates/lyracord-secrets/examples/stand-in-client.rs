//! Stands in for the client, whose records it writes with the two versions of oo7 that the client
//! links. Every value is invented. It prints what a client can see, so that runs can be compared.
//!
//! `stand-in-client <0.6|0.7> <encrypted|plain> <command>`, or `stand-in-client proxy <folder>`.

#[cfg(target_os = "linux")]
mod linux {
    use std::{collections::BTreeMap, env, error::Error, io::Read, path::Path};

    use lyracord_secrets::Proxy;

    type Outcome = Result<(), Box<dyn Error>>;

    const SERVICE: &str = "com.discord.libdiscord.storage.integrated";

    fn attributes(username: &str) -> BTreeMap<&str, &str> {
        BTreeMap::from([
            ("service", SERVICE),
            ("target", "default"),
            ("username", username),
        ])
    }

    macro_rules! client {
        ($name:ident, $oo7:ident) => {
            mod $name {
                use std::collections::BTreeMap;

                use $oo7::dbus::{Collection, Error, Item, Service};

                use super::{Outcome, attributes};

                async fn show(item: &Item) -> Outcome {
                    println!("{}", describe(item).await?);
                    Ok(())
                }

                async fn describe(item: &Item) -> Result<String, Error> {
                    let mut attributes: BTreeMap<_, _> =
                        item.attributes().await?.into_iter().collect();
                    // gnome-keyring adds this one whenever it reads its file again.
                    attributes.remove("xdg:schema");
                    let (label, secret) = (item.label().await?, item.secret().await?);
                    let secret = String::from_utf8_lossy(secret.as_bytes()).into_owned();
                    Ok(format!("{label} {attributes:?} {secret:?}"))
                }

                /// The keyring has no order.
                async fn show_all(items: Vec<Item>) -> Outcome {
                    let mut lines = Vec::new();
                    for item in &items {
                        lines.push(describe(item).await?);
                    }
                    lines.sort();
                    println!("{}", lines.join("\n"));
                    Ok(())
                }

                async fn find(collection: &Collection, username: &str) -> Result<Vec<Item>, Error> {
                    collection.search_items(&attributes(username)).await
                }

                async fn store(
                    collection: &Collection,
                    username: &str,
                    secret: &str,
                ) -> Result<Item, Error> {
                    let attributes = attributes(username);
                    collection
                        .create_item("Discord", &attributes, secret, true, None)
                        .await
                }

                pub async fn run(encrypted: bool, command: &[String]) -> Outcome {
                    let service = match encrypted {
                        true => Service::encrypted().await?,
                        false => Service::plain().await?,
                    };
                    let collection = service.default_collection().await?;
                    match command.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                        ["store", username, secret] => {
                            store(&collection, username, secret).await?;
                        }
                        ["read", username] => {
                            for item in find(&collection, username).await? {
                                if item.is_locked().await? {
                                    println!("locked");
                                } else {
                                    show(&item).await?;
                                }
                            }
                        }
                        ["unlock"] => collection.unlock(None).await?,
                        ["lock"] => collection.lock(None).await?,
                        ["delete-collection"] => collection.delete(None).await?,
                        // Everything that oo7 can do with records.
                        ["everything"] => {
                            let item = store(&collection, "1:token", "first").await?;
                            show(&item).await?;
                            store(&collection, "1:token", "second").await?;
                            show(&item).await?;
                            store(&collection, "multi:1:grants", "grants").await?;
                            item.set_secret("third").await?;
                            item.set_label("Renamed").await?;
                            show(&item).await?;
                            let mut changed = attributes("1:token");
                            changed.insert("extra", "yes");
                            item.set_attributes(&changed).await?;
                            for username in ["1:token", "multi:1:grants", "none"] {
                                println!("search {username}");
                                show_all(find(&collection, username).await?).await?;
                            }
                            println!("search without service");
                            let other = BTreeMap::from([("target", "default")]);
                            show_all(collection.search_items(&other).await?).await?;
                            println!("all");
                            show_all(collection.items().await?).await?;
                            item.delete(None).await?;
                            println!("left {}", find(&collection, "1:token").await?.len());
                            println!("deleted: {:?}", item.secret().await.is_err());
                        }
                        _ => return Err("unknown command".into()),
                    }
                    Ok(())
                }
            }
        };
    }

    client!(older, oo7_06);
    client!(newer, oo7);

    /// Runs the proxy until its input ends.
    fn proxy(folder: &str) -> Outcome {
        let proxy = Proxy::start(Path::new(folder), &env::var("DBUS_SESSION_BUS_ADDRESS")?)?;
        println!("{}", proxy.address());
        std::io::stdin().read_to_end(&mut Vec::new())?;
        Ok(())
    }

    pub fn main() -> Outcome {
        let arguments: Vec<String> = env::args().skip(1).collect();
        if let [command, folder] = &arguments[..]
            && command == "proxy"
        {
            return proxy(folder);
        }
        let [version, session, command @ ..] = &arguments[..] else {
            return Err("arguments are missing".into());
        };
        let encrypted = session == "encrypted";
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        match version.as_str() {
            "0.6" => runtime.block_on(older::run(encrypted, command)),
            "0.7" => runtime.block_on(newer::run(encrypted, command)),
            _ => Err("unknown version".into()),
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {}
