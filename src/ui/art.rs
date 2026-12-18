// VGN Hub: https://hub.vgnlab.com/assets/images-BRj5GHp3.js
// Front and underside renders are bundled locally. Some finishes share the same base.
use gpui::{ImageSource, Resource, SharedString};

pub(super) struct Skin {
    pub name: &'static str,
    pub top: Artwork,
    pub base: Artwork,
}

#[derive(Clone, Copy)]
pub(super) struct Artwork {
    path: &'static str,
    bytes: &'static [u8],
}

impl From<Artwork> for ImageSource {
    fn from(art: Artwork) -> Self {
        Self::Resource(Resource::Embedded(SharedString::new_static(art.path)))
    }
}

macro_rules! webp {
    ($name:ident, $suffix:literal) => {
        Artwork {
            path: concat!("mice/", stringify!($name), $suffix, ".webp"),
            bytes: include_bytes!(concat!(
                "../../assets/mice/",
                stringify!($name),
                $suffix,
                ".webp"
            )),
        }
    };
}

macro_rules! catalog {
    (@base $front:ident) => { webp!($front, "Back") };
    (@base $front:ident => $base:ident) => { webp!($base, "") };
    ($($group:ident { $($front:ident $(=> $base:ident)?),+ }),+ $(,)?) => {
        $(static $group: &[Skin] = &[$(Skin {
            name: stringify!($front),
            top: webp!($front, ""),
            base: catalog!(@base $front $(=> $base)?),
        }),+];)+

        pub(super) fn load(path: &str) -> Option<&'static [u8]> {
            if !path.starts_with("mice/") {
                return None;
            }
            [$($group),+]
                .into_iter()
                .flatten()
                .flat_map(|skin| [skin.top, skin.base])
                .find(|art| art.path == path)
                .map(|art| art.bytes)
        }
    };
}

catalog! {
    F1 { f1BLACK, f1WHITE },
    F1_MOBA { f1MobaBLACK => f1BLACKBack, f1MobaWHITE => f1WHITEBack },
    F1_PRO {
        f1ProMaxBLACK => f1BLACKBack, f1ProMaxWHITE => f1WHITEBack,
        f1ProMaxCUJOH, f1ProMaxKUJO, f1ProMaxRANNI, f1ProMaxTARNISHED
    },
    F1_SE { f1SEBLACK, f1SEWHITE, f1SEBLUE, f1SEROSERED },
    F2 { f2BLACK, f2WHITE, f2PINK, f2GREEN },
    Y2 { y2BLACK, y2BLUE, y2WHITE },
    Y2_MASTER { y2MasterBLACK, y2MasterWHITE, y2MasterBLUE, y2MasterPINK, y2MasterORANGE },
    D3 {
        dragonfly3BLACK, dragonfly3WHITE, dragonfly3ROSERED,
        dragonfly3PANDA, dragonfly3ORANGE, dragonfly3BLUE
    },
    KING {
        kingSILVER, kingWHITE, kingCRYSTALSILVER, kingCHERRYPINK, kingCHERRYPINKS, kingMINTGREEN
    },
    F2_MASTER {
        f2MasterBLACK, f2MasterWHITE, f2MasterBLACKFAN, f2MasterGREEN, f2MasterMAGENTA,
        f2MasterPINK, f2MasterRACINGGREEN, f2MasterRACINGRED, f2MasterSUPERCARRED
    },
    F1_V2 { f1V2BLACK, f1V2WHITE, f1V2ROSERED },
    F1_V2_PLUS { f1V2JiaBLACK, f1V2JiaWHITE, f1V2JiaROSERED },
    F1_V5 { f1V5BLACK, f1V5WHITE, f1V5ROSERED, f1V5CPRED },
    F1_V5_ULTRA { f1V5UltraBLACK, f1V5UltraWHITE, f1V5UltraROSERED },
    FALCON { falcon3BLACK, falcon3WHITE, falcon3SUPERCARRED },
    D3_MINI { dragonfly3MiniHHZS, dragonfly3MiniLZZS, dragonfly3MiniWHITE, dragonfly3MiniBLACK },
    D3_MINI_SE { dragonfly3MiniSEROSERED, dragonfly3MiniSEWHITE, dragonfly3MiniSEBLACK },
    F2_V2 { f2BLACK },
    D3_RT { dragonfly3WHITE },
    M3 { dragonflyM3WHITE, dragonflyM3BLACK },
}

type Selection = (&'static [Skin], &'static str);

// A single radio receiver can be paired to several different mouse families.
pub(super) fn select(pid: u16, variant: Option<(u8, u8)>) -> Selection {
    match variant {
        Some((2, mid)) => match mid {
            1 | 3 | 23 | 25 => (F1_PRO, "f1ProMaxWHITE"),
            2 | 4 | 24 | 26 => (F1_PRO, "f1ProMaxBLACK"),
            5 | 33 => (F1_MOBA, "f1MobaWHITE"),
            6 => (F1_MOBA, "f1MobaBLACK"),
            19 | 21 => (F1, "f1WHITE"),
            20 | 22 => (F1, "f1BLACK"),
            48 => (F1_PRO, "f1ProMaxTARNISHED"),
            52 => (F1_PRO, "f1ProMaxCUJOH"),
            _ => by_pid(pid),
        },
        Some((109 | 118, mid)) => match mid {
            1 | 9 => (F2, "f2BLACK"),
            2..=5 => (Y2, "y2WHITE"),
            6 | 10 => (F2, "f2WHITE"),
            7 | 11 => (F2, "f2GREEN"),
            8 | 12 => (F2, "f2PINK"),
            13 => (F1_SE, "f1SEBLACK"),
            14 => (F1_SE, "f1SEWHITE"),
            15 => (F1_SE, "f1SEROSERED"),
            16 => (F1_SE, "f1SEBLUE"),
            17 | 21 => (Y2_MASTER, "y2MasterBLACK"),
            18 | 22 | 25 | 62 => (Y2_MASTER, "y2MasterWHITE"),
            19 | 23 | 26 | 63 => (Y2_MASTER, "y2MasterPINK"),
            20 | 24 | 27 => (Y2_MASTER, "y2MasterBLUE"),
            28 | 32 => (F2_MASTER, "f2MasterBLACK"),
            29 | 33 | 65 | 72 | 76 => (F2_MASTER, "f2MasterWHITE"),
            30 | 34 => (F2_MASTER, "f2MasterPINK"),
            31 | 35 => (F2_MASTER, "f2MasterGREEN"),
            36 | 38 => (F2_MASTER, "f2MasterMAGENTA"),
            37 | 39 | 64 | 71 | 75 => (F2_MASTER, "f2MasterBLACKFAN"),
            40 | 43 | 59 => (D3, "dragonfly3BLACK"),
            41 | 44 | 58 => (D3, "dragonfly3ROSERED"),
            42 | 45 | 57 => (D3, "dragonfly3WHITE"),
            46 => (F2_MASTER, "f2MasterSUPERCARRED"),
            47 | 48 | 60 => (D3, "dragonfly3ORANGE"),
            55 | 56 => (Y2_MASTER, "y2MasterORANGE"),
            61 => (D3, "dragonfly3PANDA"),
            66 | 73 => (F2_MASTER, "f2MasterRACINGGREEN"),
            68 => (D3_MINI_SE, "dragonfly3MiniSEBLACK"),
            69 => (D3_MINI_SE, "dragonfly3MiniSEWHITE"),
            70 => (D3_MINI_SE, "dragonfly3MiniSEROSERED"),
            74 => (F2_MASTER, "f2MasterRACINGRED"),
            77 => (F1_V2_PLUS, "f1V2JiaWHITE"),
            78 => (F1_V2_PLUS, "f1V2JiaROSERED"),
            79 => (F1_V2_PLUS, "f1V2JiaBLACK"),
            _ => by_pid(pid),
        },
        _ => by_pid(pid),
    }
}

fn by_pid(pid: u16) -> Selection {
    match pid {
        0x6002 | 0x7002 | 0x10ac | 0x10ad => (KING, "kingSILVER"),
        0xf511 | 0xfb50 | 0xfb51 => (F1_SE, "f1SEWHITE"),
        0xf502 | 0xf50a | 0xf50b | 0xf503 | 0xf505 => (F1_PRO, "f1ProMaxWHITE"),
        0xf506 => (F1_MOBA, "f1MobaWHITE"),
        0xfb3d | 0xfb3e => (Y2, "y2WHITE"),
        0xfb52..=0xfb55 | 0x1034 | 0x1a2f | 0x1008 | 0x1a08 | 0x100a | 0x1a09 | 0x100b | 0x1a0a => {
            (Y2_MASTER, "y2MasterWHITE")
        }
        0xfb56 | 0xfb57 | 0x1032 | 0x102d | 0x1035 | 0x1036 | 0x1a30 | 0x1a31 => {
            (F2_MASTER, "f2MasterWHITE")
        }
        0x1039 | 0x1a33 => (D3_MINI_SE, "dragonfly3MiniSEWHITE"),
        0x103c | 0x103d | 0x1a35 | 0x1a36 => (D3_MINI, "dragonfly3MiniWHITE"),
        0x1045 | 0x1a3e => (D3_RT, "dragonfly3WHITE"),
        0x1048 | 0x1a41 => (F2_V2, "f2BLACK"),
        0x1017 | 0x1a14 | 0x1019 | 0x1a16 => (F1_V2, "f1V2WHITE"),
        0x1015 | 0x1a13 | 0x101b | 0x1a18 | 0x1033 | 0x1a2e | 0x1038 | 0x1a32 | 0x103e | 0x1a37 => {
            (F1_V2_PLUS, "f1V2JiaWHITE")
        }
        0x1025 | 0x1026 | 0x1a22 | 0x1a23 | 0x1042 | 0x1043 | 0x1a3b | 0x1a3c => {
            (F1_V5, "f1V5WHITE")
        }
        0x102f | 0x1a2b => (F1_V5_ULTRA, "f1V5UltraWHITE"),
        0x102e | 0x1a2a | 0x1037 | 0x1a29 => (FALCON, "falcon3BLACK"),
        0x1053 | 0x1a44 => (M3, "dragonflyM3WHITE"),
        0x4042 | 0x1001 | 0x1a01 | 0x1003 | 0x1a03 | 0x1004 | 0x1a04 => (D3, "dragonfly3BLACK"),
        0xfb59 | 0x1005 | 0x1a05 | 0x101d | 0x1a1a | 0x1028 | 0x1a25 | 0x1023 | 0x1024 | 0x1a20
        | 0x1a21 | 0x1059 | 0x1a4a => (D3, "dragonfly3WHITE"),
        _ => (&[], ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiver_can_switch_models_and_finishes() {
        let choose = |variant| select(0xfb49, variant).1;
        assert_eq!(choose(None), "");
        assert_eq!(choose(Some((118, 6))), "f2WHITE");
        assert_eq!(choose(Some((118, 8))), "f2PINK");
        assert_eq!(choose(Some((2, 6))), "f1MobaBLACK");
        assert_eq!(select(0x1a3b, None).1, select(0x1042, None).1);
    }

    #[test]
    fn finishes_sharing_an_underside_use_the_same_embedded_resource() {
        let ImageSource::Resource(Resource::Embedded(base)) = F1_MOBA[0].base.into() else {
            panic!("base must be a window-cacheable embedded resource");
        };
        let ImageSource::Resource(Resource::Embedded(shared)) = F1_PRO[0].base.into() else {
            panic!("base must be a window-cacheable embedded resource");
        };
        assert_eq!(base, shared);
        assert_eq!(&load(base.as_ref()).unwrap()[8..12], b"WEBP");
        assert!(load("mice/f1MobaBLACKBack.webp").is_none());
    }
}
