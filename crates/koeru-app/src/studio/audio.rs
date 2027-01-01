//! 音声の操作の結果を、契約の側へ渡すための読み出し。 操作そのものは `devices` と
//! `playback` が持つ。

use koeru_audio::backend::current as mac;
use koeru_audio::{Device, DeviceId};
use koeru_core::leak::LeakCheck;
use koeru_runtime::audio::{ChannelSource, InputLeaseId};

use super::Studio;
use crate::capture_lease::CaptureLease;
use crate::playback_lease::Clip;

impl Studio {
    /// 開いている入力への貸与。
    pub(crate) fn input_id(&self) -> Option<InputLeaseId> {
        self.lease.as_ref().map(CaptureLease::id)
    }

    /// 開いているストリームの機器。 開いていなければ `None`。
    ///
    /// `device` だけで見ない。 抜けたマイクの選択は、ストリームを落としたあとも残る。
    pub(crate) fn open_device(&self) -> Option<DeviceId> {
        self.lease.as_ref().and(self.device.clone())
    }

    /// 入力を選んだままか。 無音と判定すると未選択へ戻る（[`Studio::probe_input`]）。
    pub(crate) fn input_selected(&self) -> bool {
        self.session.device() == Device::Selected
    }

    /// どこからモノラルを作っているか。 開いていなければ `None`。
    pub(crate) fn channel_source(&self) -> Option<ChannelSource> {
        let source = self.capture()?.source_channel();
        let mixed = source == mac::MIX_ALL;
        Some(ChannelSource {
            mixed,
            channel: (!mixed).then(|| u32::try_from(source).unwrap_or(0)),
            may_mix: self.may_mix,
        })
    }

    /// 最後に確かめた回り込み。
    pub(crate) const fn last_leak(&self) -> Option<LeakCheck> {
        self.leak
    }

    /// いまの単発の再生。
    pub(crate) const fn clip(&self) -> Option<Clip> {
        self.output.clip()
    }
}
