//! RDP 原生剪贴板与音频虚拟通道。

use anyhow::Result;
use ironrdp::cliprdr::{
    CliprdrClient,
    backend::{ClipboardMessage, ClipboardMessageProxy},
};
use ironrdp::dvc::DrdynvcClient;
use ironrdp::pdu::pdu_other_err;
use ironrdp::rdpsnd::client::{DVC_CHANNEL_NAME, RdpsndDvcState};
use ironrdp::session::ActiveStage;
use ironrdp_rdpeai::client::RdpeaiClient;
use ironrdp_rdpsnd_native::{
    DeviceSelector, Direction, RdpeaiCaptureBackend,
    cpal::{PlaybackConfig, RdpsndBackend},
    list_devices,
};
use tokio::sync::mpsc;

use crate::rdp::Cmd;

/// 将原生窗口线程的剪贴板事件按序交给网络线程。
#[derive(Debug)]
pub(crate) struct ClipTx(pub mpsc::UnboundedSender<ClipboardMessage>);

impl ClipboardMessageProxy for ClipTx {
    fn send_clipboard_message(&self, message: ClipboardMessage) {
        let _ = self.0.send(message);
    }
}

/// 把原生剪贴板事件交给 CLIPRDR 编码。
pub(crate) fn clip_frame(stage: &mut ActiveStage, event: ClipboardMessage) -> Result<Vec<u8>> {
    let Some(client) = stage.get_svc_processor_mut::<CliprdrClient>() else {
        return Ok(Vec::new());
    };
    let messages = match event {
        ClipboardMessage::SendInitiateCopy(formats) => client.initiate_copy(&formats),
        ClipboardMessage::SendInitiateFileCopy(files) if client.is_ready() => {
            client.initiate_file_copy(files)
        }
        ClipboardMessage::SendInitiatePaste(format) if client.is_ready() => {
            client.initiate_paste(format)
        }
        ClipboardMessage::SendFormatData(response) if client.is_ready() => {
            client.submit_format_data(response)
        }
        ClipboardMessage::SendFileContentsRequest(request) => client.request_file_contents(request),
        ClipboardMessage::SendFileContentsResponse(response) if client.is_ready() => {
            client.submit_file_contents(response)
        }
        ClipboardMessage::Error(error) => {
            mirrorage_core::loc!(
                eprintln,
                "RDP 剪贴板错误: {error}",
                "RDP clipboard error: {error}"
            );
            return Ok(Vec::new());
        }
        _ => return Ok(Vec::new()),
    };
    match messages {
        Ok(messages) => Ok(stage.process_svc_processor_messages(messages)?),
        Err(error) => {
            mirrorage_core::loc!(
                eprintln,
                "RDP 剪贴板请求失败: {error}",
                "RDP clipboard request failed: {error}"
            );
            Ok(Vec::new())
        }
    }
}

/// 从共用设置选择 Windows 播放端点。
pub(crate) fn playback(device: Option<&str>) -> PlaybackConfig {
    let mut config = PlaybackConfig::default();
    if let Some(device) = device {
        config.device = DeviceSelector::parse(device);
        if let DeviceSelector::Name(raw) = &config.device
            && let Some(endpoint) = list_devices(Direction::Output)
                .into_iter()
                .find(|endpoint| {
                    endpoint
                        .id
                        .split_once(':')
                        .is_some_and(|(host, id)| host.eq_ignore_ascii_case("wasapi") && id == raw)
                })
        {
            config.device = DeviceSelector::Id(endpoint.id);
        }
    }
    config
}

/// 注册扬声器与可选麦克风，使用 IronRDP 的原生设备后端。
pub(crate) fn audio(
    mut dvc: DrdynvcClient,
    commands: mpsc::Sender<Cmd>,
    microphone: bool,
    config: PlaybackConfig,
) -> DrdynvcClient {
    let playback = RdpsndDvcState::new(Box::new(RdpsndBackend::with_config(config)));
    dvc = dvc.with_dynamic_channel_factory(DVC_CHANNEL_NAME, move || playback.channel());
    if microphone {
        dvc = dvc.with_dynamic_channel_factory(ironrdp_rdpeai::CHANNEL_NAME, move || {
            let commands = commands.clone();
            RdpeaiClient::new(
                Box::new(RdpeaiCaptureBackend::new()),
                Box::new(move |channel, messages| {
                    commands
                        .try_send(Cmd::Dvc(channel, messages))
                        .map_err(|_| pdu_other_err!("RDP microphone uplink queue closed or full"))
                }),
            )
        });
    }
    dvc
}
