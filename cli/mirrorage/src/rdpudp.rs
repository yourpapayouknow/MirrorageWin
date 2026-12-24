//! 可靠 RDP-UDP 与 TCP 动态通道路由。

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use ironrdp::connector::MultitransportResult;
use ironrdp::core::{decode, encode_vec};
use ironrdp::dvc::pdu::SoftSyncTunnelType;
use ironrdp::pdu::rdp::autodetect::{
    AutoDetectRequest, AutoDetectResponse, BW_RESULTS_CONTINUOUS, BW_START_RELIABLE_UDP,
    BW_STOP_RELIABLE_UDP,
};
use ironrdp::pdu::rdp::multitransport::{
    MultitransportRequestPdu, MultitransportResponsePdu, RequestedProtocol,
};
use ironrdp::session::ActiveStage;
use ironrdp::svc::SvcMessage;
use ironrdp_rdpemt::pdu::{SubHeaderType, TunnelSubHeader};
use ironrdp_rdpeudp_tokio::{MultitransportBootstrap, TunnelMessage, UdpTlsConfig, UdpTransport};
use ironrdp_tokio::FramedWrite;

pub(crate) const RELIABLE: SoftSyncTunnelType = SoftSyncTunnelType::RELIABLE_UDP;

pub(crate) struct Udp {
    pub transport: Option<UdpTransport>,
    pub enabled: bool,
    pub peer: SocketAddr,
    pub host: String,
    pub tls: UdpTlsConfig,
    pub attempted: bool,
    pub measurement: Option<(Instant, u32)>,
    pub pending: Option<Vec<u8>>,
}

pub(crate) enum UdpPacket {
    Tunnel(TunnelMessage),
    Deferred(Vec<u8>),
}

impl Udp {
    /// 初始化可靠 UDP 隧道，失败时让服务端继续使用 TCP。
    pub(crate) async fn open(
        &mut self,
        request: MultitransportRequestPdu,
        soft_sync: bool,
    ) -> MultitransportResult {
        let failure = MultitransportResult::Failure(MultitransportResponsePdu::E_ABORT);
        if !self.enabled
            || !soft_sync
            || self.attempted
            || request.requested_protocol != RequestedProtocol::UdpFecR
        {
            return failure;
        }
        self.attempted = true;
        let mut bootstrap = MultitransportBootstrap::new(request);
        bootstrap.windows_cookie();
        let result = tokio::time::timeout(
            Duration::from_secs(4),
            bootstrap.connect(
                self.peer,
                self.host.clone(),
                Default::default(),
                self.tls.clone(),
            ),
        )
        .await;
        match result {
            Ok(Ok(())) => {
                self.transport = bootstrap.take_transport();
                if self.transport.is_some() {
                    mirrorage_core::loc!(
                        eprintln,
                        "RDP 已建立可靠 UDP 隧道",
                        "RDP reliable UDP tunnel established"
                    );
                    return MultitransportResult::Success;
                }
            }
            Ok(Err(error)) => mirrorage_core::loc!(
                eprintln,
                "RDP UDP 协商失败: {error}",
                "RDP UDP negotiation failed: {error}"
            ),
            Err(_) => mirrorage_core::loc!(
                eprintln,
                "RDP UDP 协商超时",
                "RDP UDP negotiation timed out"
            ),
        }
        mirrorage_core::loc!(
            eprintln,
            "RDP UDP 隧道未建立，继续使用 TCP",
            "RDP UDP tunnel not established; continuing over TCP"
        );
        failure
    }

    /// 在 Soft-Sync 完成前接收探测，已保存的早到数据按原序交付。
    pub(crate) async fn recv(&mut self, selected: bool) -> Result<UdpPacket> {
        if selected && let Some(payload) = self.pending.take() {
            return Ok(UdpPacket::Deferred(payload));
        }
        if let Some(transport) = self.transport.as_mut().filter(|_| self.pending.is_none()) {
            transport
                .recv_message()
                .await
                .map(UdpPacket::Tunnel)
                .context(mirrorage_core::locale::tr(
                    "RDP 可靠 UDP 隧道断开",
                    "RDP reliable UDP tunnel disconnected",
                ))
        } else {
            std::future::pending().await
        }
    }

    /// 在 Soft-Sync 前撤下无法收发的可选 UDP 隧道。
    pub(crate) async fn packet(
        &mut self,
        packet: Result<UdpPacket>,
        selected: bool,
    ) -> Result<Option<Vec<u8>>> {
        let result = match packet {
            Ok(packet) => self.unpack(packet, selected).await,
            Err(error) => Err(error),
        };
        match result {
            Err(error) if !selected => {
                self.transport = None;
                self.measurement = None;
                self.pending = None;
                mirrorage_core::loc!(
                    eprintln,
                    "RDP UDP 隧道在切换前不可用，继续使用 TCP: {error}",
                    "RDP UDP tunnel unavailable before switch; continuing over TCP: {error}"
                );
                Ok(None)
            }
            result => result,
        }
    }

    /// 回复 RDPEMT 探测并暂存 Soft-Sync 前到达的一条应用数据。
    async fn unpack(&mut self, packet: UdpPacket, selected: bool) -> Result<Option<Vec<u8>>> {
        let packet = match packet {
            UdpPacket::Deferred(payload) => return Ok(Some(payload)),
            UdpPacket::Tunnel(packet) => packet,
        };
        if let Some((_, bytes)) = self.measurement.as_mut() {
            *bytes = bytes.saturating_add(u32::try_from(packet.data.len()).unwrap_or(u32::MAX));
        }
        for header in packet.sub_headers {
            if header.sub_header_type != SubHeaderType::AutoDetectRequest {
                continue;
            }
            let request = decode::<AutoDetectRequest>(&encode_vec(&header)?)?;
            let response = match request {
                AutoDetectRequest::RttRequest {
                    sequence_number, ..
                } => Some(AutoDetectResponse::RttResponse { sequence_number }),
                AutoDetectRequest::BandwidthMeasureStart {
                    request_type: BW_START_RELIABLE_UDP,
                    ..
                } => {
                    self.measurement = Some((Instant::now(), 0));
                    None
                }
                AutoDetectRequest::BandwidthMeasureStop {
                    sequence_number,
                    request_type: BW_STOP_RELIABLE_UDP,
                    ..
                } => {
                    let (time_delta_ms, byte_count) =
                        self.measurement.take().map_or((1, 0), |(start, bytes)| {
                            (
                                u32::try_from(start.elapsed().as_millis())
                                    .unwrap_or(u32::MAX)
                                    .max(1),
                                bytes,
                            )
                        });
                    Some(AutoDetectResponse::BandwidthMeasureResults {
                        sequence_number,
                        response_type: BW_RESULTS_CONTINUOUS,
                        time_delta_ms,
                        byte_count,
                    })
                }
                _ => None,
            };
            if let Some(response) = response {
                let transport = self.transport.as_ref().context(mirrorage_core::locale::tr(
                    "RDP 可靠 UDP 隧道不可用",
                    "RDP reliable UDP tunnel unavailable",
                ))?;
                let encoded = encode_vec(&response)?;
                transport
                    .send_message(TunnelMessage {
                        sub_headers: vec![TunnelSubHeader {
                            sub_header_type: SubHeaderType::AutoDetectResponse,
                            data: encoded[2..].to_vec(),
                        }],
                        data: Vec::new(),
                    })
                    .await?;
            }
        }
        let payload = (!packet.data.is_empty()).then_some(packet.data);
        if selected {
            Ok(payload)
        } else {
            self.pending = payload;
            Ok(None)
        }
    }

    /// 按 Soft-Sync 路由发出动态通道的确认、输入和控制消息。
    pub(crate) async fn send(
        &self,
        stage: &mut ActiveStage,
        framed: &mut impl FramedWrite,
        channel: u32,
        messages: Vec<SvcMessage>,
        tunneled: bool,
    ) -> Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        if tunneled || stage.dvc_tunnel_for_channel(channel) == Some(RELIABLE) {
            let transport = self.transport.as_ref().context(mirrorage_core::locale::tr(
                "RDP 可靠 UDP 隧道不可用",
                "RDP reliable UDP tunnel unavailable",
            ))?;
            for message in messages {
                transport.send(message.encode_unframed_pdu()?).await?;
            }
        } else {
            framed
                .write_all(&stage.encode_dvc_messages(messages)?)
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 探测先于 Soft-Sync 生效，早到数据在切换后只交付一次。
    #[tokio::test]
    async fn early_udp() {
        let mut udp = Udp {
            transport: None,
            enabled: true,
            peer: "127.0.0.1:3389".parse().unwrap(),
            host: "localhost".into(),
            tls: UdpTlsConfig::new("localhost:3389".into()),
            attempted: true,
            measurement: None,
            pending: None,
        };
        let probe = encode_vec(&AutoDetectRequest::BandwidthMeasureStart {
            sequence_number: 1,
            request_type: BW_START_RELIABLE_UDP,
        })
        .unwrap();
        let control = TunnelMessage {
            sub_headers: vec![TunnelSubHeader {
                sub_header_type: SubHeaderType::AutoDetectRequest,
                data: probe[2..].to_vec(),
            }],
            data: Vec::new(),
        };
        assert!(
            udp.packet(Ok(UdpPacket::Tunnel(control)), false)
                .await
                .unwrap()
                .is_none()
        );

        let early = TunnelMessage::from(vec![1, 2, 3]);
        assert!(
            udp.packet(Ok(UdpPacket::Tunnel(early)), false)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(udp.measurement.map(|(_, bytes)| bytes), Some(3));
        assert!(
            tokio::time::timeout(Duration::from_millis(2), udp.recv(false))
                .await
                .is_err()
        );

        let packet = udp.recv(true).await.unwrap();
        assert_eq!(
            udp.packet(Ok(packet), true).await.unwrap(),
            Some(vec![1, 2, 3])
        );
        assert!(udp.pending.is_none());
        assert_eq!(udp.measurement.map(|(_, bytes)| bytes), Some(3));

        // 隧道已关闭时，发送探测应答会失败。仅在切换前允许回退。
        let probe = encode_vec(&AutoDetectRequest::rtt_continuous(2)).unwrap();
        let probe = TunnelMessage {
            sub_headers: vec![TunnelSubHeader {
                sub_header_type: SubHeaderType::AutoDetectRequest,
                data: probe[2..].to_vec(),
            }],
            data: Vec::new(),
        };
        assert!(
            udp.packet(Ok(UdpPacket::Tunnel(probe.clone())), true)
                .await
                .is_err()
        );
        assert!(
            udp.packet(Ok(UdpPacket::Tunnel(probe)), false)
                .await
                .unwrap()
                .is_none()
        );
        assert!(udp.measurement.is_none());
    }
}
