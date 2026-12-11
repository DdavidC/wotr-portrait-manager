use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const VERSION: u32 = 1;
pub const ROLE_PREFIX: &str = "CustomNpcPortraits - ";

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Slot {
    Full,
    Medium,
    Small,
}
impl Slot {
    pub const ALL: [Self; 3] = [Self::Full, Self::Medium, Self::Small];
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "Fulllength.png",
            Self::Medium => "Medium.png",
            Self::Small => "Small.png",
        }
    }
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::Full => (692, 1024),
            Self::Medium => (330, 432),
            Self::Small => (185, 242),
        }
    }
    pub fn index(self) -> usize {
        match self {
            Self::Full => 0,
            Self::Medium => 1,
            Self::Small => 2,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRoot {
    pub id: String,
    pub path: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub png: bool,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PortraitAsset {
    pub id: String,
    pub source_id: String,
    pub path: PathBuf,
    pub label: String,
    pub slots: [Option<ImageInfo>; 3],
    pub original: Option<ImageInfo>,
    pub thumbnail: Option<PathBuf>,
    pub online: bool,
    pub suggested: TargetSpec,
}
impl PortraitAsset {
    pub fn is_original(&self) -> bool {
        self.original.is_some()
    }
    pub fn issues(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.online {
            out.push("來源離線".into());
        }
        if let Some(info) = &self.original {
            if let Some(e) = &info.error {
                out.push(e.clone());
            }
            return out;
        }
        for slot in Slot::ALL {
            match &self.slots[slot.index()] {
                None => out.push(format!("缺少 {}", slot.name())),
                Some(i) => {
                    if let Some(e) = &i.error {
                        out.push(format!("{}: {e}", slot.name()));
                    }
                    if !i.png {
                        out.push(format!("{} 實際不是 PNG，請另存轉換", slot.name()));
                    }
                    if (i.width, i.height) != slot.size() {
                        out.push(format!("{} 尺寸 {} × {}", slot.name(), i.width, i.height));
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum TargetKind {
    #[default]
    General,
    Character,
    Npc,
}
impl TargetKind {
    pub const ALL: [Self; 3] = [Self::General, Self::Character, Self::Npc];
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "一般自訂肖像",
            Self::Character => "主角／隊友／傭兵",
            Self::Npc => "NPC",
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TargetSpec {
    pub kind: TargetKind,
    pub name: String,
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Conflict {
    #[default]
    Skip,
    Overwrite,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeploymentRequest {
    pub asset: PortraitAsset,
    pub target: TargetSpec,
    pub conflict: Conflict,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CropFrame {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}
impl Default for CropFrame {
    fn default() -> Self {
        Self {
            x: 0.5,
            y: 0.5,
            zoom: 1.0,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CropRecipe {
    pub original: PathBuf,
    pub frames: [CropFrame; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mapping {
    pub asset_id: String,
    pub target: TargetSpec,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppState {
    pub version: u32,
    pub game_data: PathBuf,
    pub game_install: PathBuf,
    pub sources: Vec<SourceRoot>,
    pub assets: Vec<PortraitAsset>,
    pub mappings: Vec<Mapping>,
}
impl Default for AppState {
    fn default() -> Self {
        let user = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default();
        Self {
            version: VERSION,
            game_data: user.join("AppData/LocalLow/Owlcat Games/Pathfinder Wrath Of The Righteous"),
            game_install: PathBuf::from(
                "D:/SteamLibrary/steamapps/common/Pathfinder Second Adventure",
            ),
            sources: vec![],
            assets: vec![],
            mappings: vec![],
        }
    }
}
