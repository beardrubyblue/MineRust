//! The only valid path to Play is a matching core pack followed by Finish ACK.
use crate::registry::Registries;
use minerust_protocol::{
    GAME_VERSION,
    configuration::{self, ClientPacket, RegistryPackets},
};
use std::{io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    time::timeout,
};

const DEADLINE: Duration = Duration::from_secs(30);
const AUXILIARY_LIMIT: usize = 32;

pub struct Settings {
    pub view_distance: u8,
}

pub struct Configuration {
    packets: RegistryPackets,
    registry_count: usize,
    tag_count: usize,
}

enum WaitingFor {
    KnownPacks,
    Finish,
}

impl Configuration {
    pub fn new(data: &Registries) -> io::Result<Self> {
        let registries = data
            .synchronized()
            .iter()
            .map(|r| (r.key.as_str(), r.entries.as_slice()));
        let groups = data.tag_groups().iter().map(|group| {
            let tags = group
                .tags
                .iter()
                .map(|t| (t.key.as_str(), t.ids.as_slice()));
            (group.registry.as_str(), tags)
        });
        Ok(Self {
            packets: RegistryPackets::encode(registries, groups)?,
            registry_count: data.synchronized().len(),
            tag_count: data.tag_groups().iter().map(|g| g.tags.len()).sum(),
        })
    }

    pub async fn run<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: &mut S,
    ) -> io::Result<Option<Settings>> {
        // One absolute deadline includes both reads and all writes. An incomplete
        // write on expiry must close the transport, never resume it with a new frame.
        timeout(DEADLINE, self.exchange(stream)).await?
    }

    async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: &mut S,
    ) -> io::Result<Option<Settings>> {
        configuration::offer(stream).await?;
        let mut waiting = WaitingFor::KnownPacks;
        let mut auxiliary = 0;
        let mut settings = Settings { view_distance: 4 };
        loop {
            let event = configuration::read(stream).await?;
            match (&waiting, event) {
                (WaitingFor::KnownPacks, ClientPacket::KnownPacks { core: true }) => {
                    self.packets.send_and_finish(stream).await?;
                    println!(
                        "Configuration · minecraft:core {GAME_VERSION} · отправлено реестров {} · тегов {} · Finish Configuration",
                        self.registry_count, self.tag_count
                    );
                    waiting = WaitingFor::Finish;
                }
                (WaitingFor::KnownPacks, ClientPacket::KnownPacks { core: false }) => {
                    configuration::disconnect(
                        stream,
                        &format!(
                            "MineRust · Требуется встроенный пакет minecraft:core {GAME_VERSION}"
                        ),
                    )
                    .await?;
                    return Ok(None);
                }
                (WaitingFor::Finish, ClientPacket::Finish) => return Ok(Some(settings)),
                (_, ClientPacket::Information { view_distance }) => {
                    settings.view_distance = view_distance.clamp(2, 4);
                    auxiliary += 1;
                }
                (_, ClientPacket::PluginMessage) => auxiliary += 1,
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "out-of-order configuration packet",
                    ));
                }
            }
            if auxiliary > AUXILIARY_LIMIT {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "too many configuration messages",
                ));
            }
        }
    }
}
