#[derive(Default)]
pub struct Trouble {
    pub bridge: Option<&'static str>,
    pub lost: bool,
    pub audio_stopped: bool,
    pub waiting: Option<u64>,
    pub excluded: usize,
    pub unplaced: usize,
    pub save_failed: bool,
    pub cue_save_failed: bool,
    pub shortcut: bool,
    pub model: bool,
    pub record: bool,
}
impl Trouble {
    pub fn choose(&self, now: u64, black: bool) -> Option<&'static str> {
        self.bridge.or_else(|| {
            if self.save_failed {
                Some("設定を保存できません。保存先を確認してください")
            } else if black {
                Some("消灯中")
            } else if self.audio_stopped {
                Some("音の処理が止まりました。演奏を始め直してください")
            } else if self.lost {
                Some("音の入力が外れています")
            } else if self.cue_save_failed {
                Some("動き方を保存できません。演奏は続けます")
            } else if self.shortcut {
                Some("消灯キーを登録できません。ほかのアプリの設定を確認してください")
            } else if self
                .waiting
                .is_some_and(|at| now.saturating_sub(at) >= 30000)
            {
                Some("音が小さすぎます")
            } else if self.excluded > 0 {
                Some("元に戻せなかった灯を外して演奏しています")
            } else if self.unplaced > 0 {
                Some("配置がない灯を外しました。準備で灯を確認してください")
            } else if self.model {
                Some("拍を読み取れません。音の立ち上がりで光らせています")
            } else if self.record {
                Some("演奏の記録を保存できません")
            } else {
                None
            }
        })
    }
}
