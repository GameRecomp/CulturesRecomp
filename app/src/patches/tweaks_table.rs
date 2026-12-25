// SPDX-License-Identifier: MIT
//! Where the limits and comforts of `tweaks` sit in each build, found by comparing the builds with
//! the Saga's GameSaga.exe, whose addresses the community's patches give.

use super::tweaks::{Action as A, Keys, L, T};

/// Sorted by address; no address is used by two builds for different things.
pub static POINTS: [(u32, A); 418] = [
    (
        0x00406ae0,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x00406aee,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x00406be2,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (
        0x00406bf0,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (
        0x00406cb8,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x00406dba,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (
        0x00407016,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x004070e4,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x00407118,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (
        0x004071e6,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (0x004094f8, A::Searches), // Cultures 2
    (0x004096de, A::Searches), // Northland
    (0x00409796, A::Searches), // 8th Wonder, Spanish
    (0x00409d0d, A::Searches), // 8th Wonder
    (0x00409d8c, A::Searches), // the Saga
    (
        0x0040a3ca,
        A::Limit {
            limit: L::Houses,
            to: T::Reg(3),
            per: 2000,
            extra: 0,
            default: 400,
        },
    ), // Northland
    (0x0040a3dd, A::Arm),      // Northland
    (
        0x0040a3e5,
        A::Counter {
            limit: L::Houses,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // Northland
    (
        0x0040a42b,
        A::Limit {
            limit: L::Houses,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // Northland
    (
        0x0040a482,
        A::Limit {
            limit: L::Houses,
            to: T::Reg(3),
            per: 2016,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder, Spanish
    (0x0040a495, A::Arm),      // 8th Wonder, Spanish
    (
        0x0040a49d,
        A::Counter {
            limit: L::Houses,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040a4e3,
        A::Limit {
            limit: L::Houses,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040a593,
        A::Limit {
            limit: L::Humans,
            to: T::Reg(3),
            per: 2952,
            extra: 0,
            default: 1000,
        },
    ), // Cultures 2
    (0x0040a5a6, A::Arm),      // Cultures 2
    (
        0x0040a5ae,
        A::Counter {
            limit: L::Humans,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // Cultures 2
    (
        0x0040a5f4,
        A::Limit {
            limit: L::Humans,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // Cultures 2
    (
        0x0040a8ef,
        A::Limit {
            limit: L::Houses,
            to: T::Reg(3),
            per: 1084,
            extra: 0,
            default: 400,
        },
    ), // Cultures 2
    (0x0040a902, A::Arm),      // Cultures 2
    (
        0x0040a90a,
        A::Counter {
            limit: L::Houses,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // Cultures 2
    (
        0x0040a950,
        A::Limit {
            limit: L::Houses,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // Cultures 2
    (
        0x0040aa54,
        A::Limit {
            limit: L::Houses,
            to: T::Reg(3),
            per: 2016,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder
    (0x0040aa67, A::Arm),      // 8th Wonder
    (
        0x0040aa6f,
        A::Counter {
            limit: L::Houses,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder
    (
        0x0040aa78,
        A::Limit {
            limit: L::Houses,
            to: T::Reg(3),
            per: 2016,
            extra: 0,
            default: 400,
        },
    ), // the Saga
    (0x0040aa8b, A::Arm),      // the Saga
    (
        0x0040aa93,
        A::Counter {
            limit: L::Houses,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // the Saga
    (
        0x0040aab5,
        A::Limit {
            limit: L::Houses,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // 8th Wonder
    (
        0x0040aad9,
        A::Limit {
            limit: L::Houses,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 400,
        },
    ), // the Saga
    (
        0x0040ac05,
        A::Limit {
            limit: L::Humans,
            to: T::Reg(3),
            per: 2952,
            extra: 0,
            default: 1000,
        },
    ), // Northland
    (0x0040ac18, A::Arm),      // Northland
    (
        0x0040ac20,
        A::Counter {
            limit: L::Humans,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // Northland
    (
        0x0040ac66,
        A::Limit {
            limit: L::Humans,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // Northland
    (
        0x0040aca6,
        A::Limit {
            limit: L::Humans,
            to: T::Reg(3),
            per: 3160,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder, Spanish
    (0x0040acb9, A::Arm),      // 8th Wonder, Spanish
    (
        0x0040acc1,
        A::Counter {
            limit: L::Humans,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040ad07,
        A::Limit {
            limit: L::Humans,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040b11d,
        A::Limit {
            limit: L::Objects,
            to: T::Reg(3),
            per: 88,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (0x0040b132, A::Arm),      // Cultures 2
    (
        0x0040b139,
        A::Counter {
            limit: L::Objects,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (
        0x0040b179,
        A::Limit {
            limit: L::Objects,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (
        0x0040b2a1,
        A::Limit {
            limit: L::Humans,
            to: T::Reg(3),
            per: 3160,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder
    (
        0x0040b2b3,
        A::Limit {
            limit: L::Humans,
            to: T::Reg(3),
            per: 3160,
            extra: 0,
            default: 1000,
        },
    ), // the Saga
    (0x0040b2b4, A::Arm),      // 8th Wonder
    (
        0x0040b2bc,
        A::Counter {
            limit: L::Humans,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder
    (0x0040b2c6, A::Arm),      // the Saga
    (
        0x0040b2ce,
        A::Counter {
            limit: L::Humans,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // the Saga
    (
        0x0040b302,
        A::Limit {
            limit: L::Humans,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // 8th Wonder
    (
        0x0040b314,
        A::Limit {
            limit: L::Humans,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 1000,
        },
    ), // the Saga
    (
        0x0040b4ae,
        A::Limit {
            limit: L::Objects,
            to: T::Reg(3),
            per: 88,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (0x0040b4c3, A::Arm),      // Northland
    (
        0x0040b4ca,
        A::Counter {
            limit: L::Objects,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (
        0x0040b50a,
        A::Limit {
            limit: L::Objects,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (
        0x0040b554,
        A::Limit {
            limit: L::Objects,
            to: T::Reg(3),
            per: 88,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (0x0040b569, A::Arm),      // 8th Wonder, Spanish
    (
        0x0040b570,
        A::Counter {
            limit: L::Objects,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040b5b0,
        A::Limit {
            limit: L::Objects,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0040bb42,
        A::Limit {
            limit: L::Objects,
            to: T::Reg(3),
            per: 88,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (
        0x0040bb47,
        A::Limit {
            limit: L::Objects,
            to: T::Reg(3),
            per: 88,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (0x0040bb57, A::Arm),      // 8th Wonder
    (0x0040bb5c, A::Arm),      // the Saga
    (
        0x0040bb5e,
        A::Counter {
            limit: L::Objects,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (
        0x0040bb63,
        A::Counter {
            limit: L::Objects,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (
        0x0040bb9e,
        A::Limit {
            limit: L::Objects,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (
        0x0040bba3,
        A::Limit {
            limit: L::Objects,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (
        0x00416f2c,
        A::Period {
            to: T::Reg(1),
            value: 30,
        },
    ), // 8th Wonder, Spanish
    (0x00416ff3, A::CapKeep(1)), // 8th Wonder, Spanish
    (0x00416ffe, A::CapApply(1)), // 8th Wonder, Spanish
    (0x0041700e, A::CapKeep(1)), // 8th Wonder, Spanish
    (0x00417017, A::CapApply(1)), // 8th Wonder, Spanish
    (0x00417024, A::CapKeep(7)), // 8th Wonder, Spanish
    (0x0041702f, A::CapApply(7)), // 8th Wonder, Spanish
    (0x0041703f, A::CapKeep(2)), // 8th Wonder, Spanish
    (0x00417048, A::CapApply(2)), // 8th Wonder, Spanish
    (0x00417054, A::CapKeep(1)), // 8th Wonder, Spanish
    (0x0041705d, A::CapApply(1)), // 8th Wonder, Spanish
    (0x00417069, A::CapKeep(0)), // 8th Wonder, Spanish
    (0x00417074, A::CapApply(0)), // 8th Wonder, Spanish
    (
        0x0041707c,
        A::Period {
            to: T::Stack(0),
            value: 1,
        },
    ), // 8th Wonder, Spanish
    (
        0x00417656,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (
        0x0041768e,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (
        0x004176b9,
        A::Limit {
            limit: L::Tributes,
            to: T::Reg(7),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (0x004176e5, A::Chunk(6)), // Northland
    (0x004176ec, A::ChunkDone(6)), // Northland
    (
        0x00417712,
        A::Period {
            to: T::Reg(1),
            value: 30,
        },
    ), // 8th Wonder
    (
        0x00417731,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (
        0x004177b0,
        A::Period {
            to: T::Reg(1),
            value: 30,
        },
    ), // the Saga
    (0x004177d9, A::CapKeep(1)), // 8th Wonder
    (0x004177e4, A::CapApply(1)), // 8th Wonder
    (0x004177f4, A::CapKeep(1)), // 8th Wonder
    (0x004177fd, A::CapApply(1)), // 8th Wonder
    (0x0041780a, A::CapKeep(3)), // 8th Wonder
    (0x00417815, A::CapApply(3)), // 8th Wonder
    (0x00417825, A::CapKeep(2)), // 8th Wonder
    (0x0041782e, A::CapApply(2)), // 8th Wonder
    (0x0041783a, A::CapKeep(1)), // 8th Wonder
    (0x00417843, A::CapApply(1)), // 8th Wonder
    (0x0041784f, A::CapKeep(0)), // 8th Wonder
    (0x0041785a, A::CapApply(0)), // 8th Wonder
    (
        0x00417862,
        A::Period {
            to: T::Stack(0),
            value: 1,
        },
    ), // 8th Wonder
    (0x00417877, A::CapKeep(1)), // the Saga
    (0x00417882, A::CapApply(1)), // the Saga
    (0x00417892, A::CapKeep(1)), // the Saga
    (0x0041789b, A::CapApply(1)), // the Saga
    (0x004178a8, A::CapKeep(7)), // the Saga
    (0x004178b3, A::CapApply(7)), // the Saga
    (0x004178c3, A::CapKeep(2)), // the Saga
    (0x004178cc, A::CapApply(2)), // the Saga
    (0x004178d8, A::CapKeep(1)), // the Saga
    (0x004178e1, A::CapApply(1)), // the Saga
    (0x004178ed, A::CapKeep(0)), // the Saga
    (0x004178f8, A::CapApply(0)), // the Saga
    (
        0x00417900,
        A::Period {
            to: T::Stack(0),
            value: 1,
        },
    ), // the Saga
    (
        0x00417983,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder, Spanish
    (0x00417a04, A::AnyTribe), // 8th Wonder, Spanish
    (
        0x00417bb7,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder, Spanish
    (0x00417c38, A::AnyTribe), // 8th Wonder, Spanish
    (
        0x00417deb,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder, Spanish
    (0x00417e6c, A::AnyTribe), // 8th Wonder, Spanish
    (
        0x00417f56,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (
        0x00417f8e,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (
        0x00417fb9,
        A::Limit {
            limit: L::Tributes,
            to: T::Reg(7),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (0x00417fd9, A::Chunk(6)), // Cultures 2
    (0x00417fe0, A::ChunkDone(6)), // Cultures 2
    (
        0x00418025,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (
        0x0041817b,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder
    (0x00418205, A::AnyTribe), // 8th Wonder
    (
        0x00418207,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // the Saga
    (0x00418288, A::AnyTribe), // the Saga
    (0x00418302, A::InputMax), // 8th Wonder, Spanish
    (
        0x004183ad,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder
    (0x00418437, A::AnyTribe), // 8th Wonder
    (
        0x0041843b,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // the Saga
    (0x004184bc, A::AnyTribe), // the Saga
    (
        0x004185df,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // 8th Wonder
    (0x00418669, A::AnyTribe), // 8th Wonder
    (
        0x0041866f,
        A::Period {
            to: T::Stack(0),
            value: 5,
        },
    ), // the Saga
    (0x004186f0, A::AnyTribe), // the Saga
    (0x00418af5, A::InputMax), // 8th Wonder
    (0x00418b86, A::InputMax), // the Saga
    (
        0x004195de,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (
        0x00419616,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (
        0x00419641,
        A::Limit {
            limit: L::Tributes,
            to: T::Reg(7),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (0x0041966d, A::Chunk(6)), // 8th Wonder, Spanish
    (0x00419674, A::ChunkDone(6)), // 8th Wonder, Spanish
    (
        0x004196b9,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (
        0x004198ba,
        A::Limit {
            limit: L::Animals,
            to: T::Reg(5),
            per: 152,
            extra: 0,
            default: 500,
        },
    ), // Northland
    (0x004198d0, A::Arm),      // Northland
    (
        0x004198d8,
        A::Counter {
            limit: L::Animals,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // Northland
    (
        0x0041991e,
        A::Limit {
            limit: L::Animals,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // Northland
    (
        0x00419df1,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (
        0x00419e29,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (
        0x00419e54,
        A::Limit {
            limit: L::Tributes,
            to: T::Reg(7),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (
        0x00419e62,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (0x00419e80, A::Chunk(6)), // 8th Wonder
    (0x00419e87, A::ChunkDone(6)), // 8th Wonder
    (
        0x00419e9a,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (
        0x00419ec5,
        A::Limit {
            limit: L::Tributes,
            to: T::Reg(7),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (
        0x00419ecc,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (0x00419ef1, A::Chunk(6)), // the Saga
    (0x00419ef8, A::ChunkDone(6)), // the Saga
    (
        0x00419f3d,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (
        0x0041a1ed,
        A::Limit {
            limit: L::Animals,
            to: T::Reg(5),
            per: 152,
            extra: 0,
            default: 500,
        },
    ), // Cultures 2
    (0x0041a203, A::Arm),      // Cultures 2
    (
        0x0041a20b,
        A::Counter {
            limit: L::Animals,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // Cultures 2
    (
        0x0041a251,
        A::Limit {
            limit: L::Animals,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // Cultures 2
    (
        0x0041a584,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Reg(7),
            per: 132,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (0x0041a596, A::Arm),      // Northland
    (
        0x0041a59d,
        A::Counter {
            limit: L::Pathfinders,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (
        0x0041a5e3,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Northland
    (
        0x0041a789,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x0041a849,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x0041a86b,
        A::Limit {
            limit: L::Missions,
            to: T::Reg(7),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (0x0041a8a1, A::Chunk(6)), // Northland
    (0x0041a8a8, A::ChunkDone(6)), // Northland
    (
        0x0041a8b4,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x0041a8e7,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x0041aeab,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Reg(7),
            per: 132,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (0x0041aebd, A::Arm),      // Cultures 2
    (
        0x0041aec4,
        A::Counter {
            limit: L::Pathfinders,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (
        0x0041af0a,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // Cultures 2
    (
        0x0041b0aa,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x0041b16a,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x0041b18c,
        A::Limit {
            limit: L::Missions,
            to: T::Reg(7),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (0x0041b1c2, A::Chunk(6)), // Cultures 2
    (0x0041b1c9, A::ChunkDone(6)), // Cultures 2
    (
        0x0041b1d5,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x0041b208,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x0041b84c,
        A::Limit {
            limit: L::Animals,
            to: T::Reg(5),
            per: 152,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder, Spanish
    (0x0041b862, A::Arm),      // 8th Wonder, Spanish
    (
        0x0041b86a,
        A::Counter {
            limit: L::Animals,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041b8b0,
        A::Limit {
            limit: L::Animals,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c0a6,
        A::Limit {
            limit: L::Animals,
            to: T::Reg(5),
            per: 152,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder
    (0x0041c0bc, A::Arm),      // 8th Wonder
    (
        0x0041c0c4,
        A::Counter {
            limit: L::Animals,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder
    (
        0x0041c0e5,
        A::Limit {
            limit: L::Animals,
            to: T::Reg(5),
            per: 152,
            extra: 0,
            default: 500,
        },
    ), // the Saga
    (0x0041c0fb, A::Arm),      // the Saga
    (
        0x0041c103,
        A::Counter {
            limit: L::Animals,
            to: T::Stack(0x14),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // the Saga
    (
        0x0041c10a,
        A::Limit {
            limit: L::Animals,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // 8th Wonder
    (
        0x0041c149,
        A::Limit {
            limit: L::Animals,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 500,
        },
    ), // the Saga
    (
        0x0041c516,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Reg(7),
            per: 132,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (0x0041c528, A::Arm),      // 8th Wonder, Spanish
    (
        0x0041c52f,
        A::Counter {
            limit: L::Pathfinders,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c575,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c714,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c7d6,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c7f8,
        A::Limit {
            limit: L::Missions,
            to: T::Reg(7),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (0x0041c82e, A::Chunk(6)), // 8th Wonder, Spanish
    (0x0041c835, A::ChunkDone(6)), // 8th Wonder, Spanish
    (
        0x0041c841,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041c874,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x0041cd61,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Reg(7),
            per: 132,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (0x0041cd73, A::Arm),      // 8th Wonder
    (
        0x0041cd7a,
        A::Counter {
            limit: L::Pathfinders,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (
        0x0041cdaf,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Reg(7),
            per: 132,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (
        0x0041cdc0,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // 8th Wonder
    (0x0041cdc1, A::Arm),      // the Saga
    (
        0x0041cdc8,
        A::Counter {
            limit: L::Pathfinders,
            to: T::Frame(-0x8),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (
        0x0041ce0e,
        A::Limit {
            limit: L::Pathfinders,
            to: T::Stack(0),
            per: 1,
            extra: 0,
            default: 2000,
        },
    ), // the Saga
    (
        0x0041cf65,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x0041cfad,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x0041d027,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x0041d049,
        A::Limit {
            limit: L::Missions,
            to: T::Reg(7),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x0041d06f,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (0x0041d07f, A::Chunk(6)), // 8th Wonder
    (0x0041d086, A::ChunkDone(6)), // 8th Wonder
    (
        0x0041d091,
        A::Limit {
            limit: L::Missions,
            to: T::Reg(7),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x0041d092,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x0041d0c5,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (0x0041d0c7, A::Chunk(6)), // the Saga
    (0x0041d0ce, A::ChunkDone(6)), // the Saga
    (
        0x0041d0da,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x0041d10d,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x00420873,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 2944,
            extra: 28,
            default: 100,
        },
    ), // Cultures 2
    (
        0x004208e2,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 10,
        },
    ), // Cultures 2
    (
        0x0042316c,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 100,
        },
    ), // Northland
    (
        0x004231dc,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // Northland
    (
        0x00425827,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder, Spanish
    (
        0x00425911,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder, Spanish
    (
        0x00425ff0,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // 8th Wonder
    (
        0x004260c4,
        A::Limit {
            limit: L::Missions,
            to: T::Stack(0),
            per: 3544,
            extra: 28,
            default: 150,
        },
    ), // the Saga
    (
        0x004260da,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // 8th Wonder
    (
        0x004261ae,
        A::Limit {
            limit: L::Tributes,
            to: T::Stack(0),
            per: 60,
            extra: 0,
            default: 40,
        },
    ), // the Saga
    (0x00436a2e, A::Walls),    // Cultures 2
    (0x0043c115, A::Walls),    // Northland
    (0x0043e92a, A::Walls),    // 8th Wonder, Spanish
    (0x0043f2ec, A::Walls),    // 8th Wonder
    (0x0043f6c7, A::Walls),    // the Saga
    (0x00442df9, A::Exploration(0x004e8bec)), // Cultures 2
    (0x00447404, A::Exploration(0x004edb60)), // Northland
    (0x00449fd3, A::Exploration(0x004f1b88)), // 8th Wonder, Spanish
    (0x0044a921, A::Exploration(0x004f3b88)), // the Saga
    (0x0044acc5, A::Exploration(0x004f3b8c)), // 8th Wonder
    (0x004729ac, A::SpeedBoost), // 8th Wonder, Spanish
    (0x004729b3, A::SpeedBoost), // 8th Wonder, Spanish
    (0x004731f4, A::SpeedBoost), // the Saga
    (0x004731fb, A::SpeedBoost), // the Saga
    (0x00473a2b, A::SpeedBoost), // 8th Wonder
    (0x00473a32, A::SpeedBoost), // 8th Wonder
    (0x0049eab4, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eac0,
        A::FilterToggle {
            flags: 0x00558468,
            button: 0,
        },
    ), // Cultures 2
    (0x0049eac5, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049ead1,
        A::FilterToggle {
            flags: 0x00558468,
            button: 1,
        },
    ), // Cultures 2
    (0x0049ead3, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eadf,
        A::FilterToggle {
            flags: 0x00558468,
            button: 2,
        },
    ), // Cultures 2
    (0x0049eae1, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eaed,
        A::FilterToggle {
            flags: 0x00558468,
            button: 3,
        },
    ), // Cultures 2
    (0x0049eaef, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eafb,
        A::FilterToggle {
            flags: 0x00558468,
            button: 4,
        },
    ), // Cultures 2
    (0x0049eafd, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb09,
        A::FilterToggle {
            flags: 0x00558468,
            button: 5,
        },
    ), // Cultures 2
    (0x0049eb0b, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb17,
        A::FilterToggle {
            flags: 0x00558468,
            button: 6,
        },
    ), // Cultures 2
    (0x0049eb19, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb25,
        A::FilterToggle {
            flags: 0x00558468,
            button: 7,
        },
    ), // Cultures 2
    (0x0049eb27, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb33,
        A::FilterToggle {
            flags: 0x00558468,
            button: 10,
        },
    ), // Cultures 2
    (0x0049eb35, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb41,
        A::FilterToggle {
            flags: 0x00558468,
            button: 11,
        },
    ), // Cultures 2
    (0x0049eb43, A::FilterKeep(0x00558468)), // Cultures 2
    (
        0x0049eb4f,
        A::FilterToggle {
            flags: 0x00558468,
            button: 12,
        },
    ), // Cultures 2
    (0x004aa5a1, A::Shortcuts), // Cultures 2
    (0x004ab3b2, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab3be,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 0,
        },
    ), // Northland
    (0x004ab3c3, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab3cf,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 1,
        },
    ), // Northland
    (0x004ab3d1, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab3dd,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 2,
        },
    ), // Northland
    (0x004ab3df, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab3eb,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 3,
        },
    ), // Northland
    (0x004ab3ed, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab3f9,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 4,
        },
    ), // Northland
    (0x004ab3fb, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab407,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 5,
        },
    ), // Northland
    (0x004ab409, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab415,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 6,
        },
    ), // Northland
    (0x004ab417, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab423,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 7,
        },
    ), // Northland
    (0x004ab425, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab431,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 10,
        },
    ), // Northland
    (0x004ab433, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab43f,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 11,
        },
    ), // Northland
    (0x004ab441, A::FilterKeep(0x00562d88)), // Northland
    (
        0x004ab44d,
        A::FilterToggle {
            flags: 0x00562d88,
            button: 12,
        },
    ), // Northland
    (0x004ae8cc, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae8d8,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 0,
        },
    ), // 8th Wonder, Spanish
    (0x004ae8dd, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae8e9,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 1,
        },
    ), // 8th Wonder, Spanish
    (0x004ae8ee, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae8fa,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 2,
        },
    ), // 8th Wonder, Spanish
    (0x004ae8fc, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae908,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 3,
        },
    ), // 8th Wonder, Spanish
    (0x004ae90a, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae916,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 4,
        },
    ), // 8th Wonder, Spanish
    (0x004ae918, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae924,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 5,
        },
    ), // 8th Wonder, Spanish
    (0x004ae926, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae932,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 6,
        },
    ), // 8th Wonder, Spanish
    (0x004ae934, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae940,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 7,
        },
    ), // 8th Wonder, Spanish
    (0x004ae942, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae94e,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 8,
        },
    ), // 8th Wonder, Spanish
    (0x004ae950, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae95c,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 11,
        },
    ), // 8th Wonder, Spanish
    (0x004ae95e, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae96a,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 12,
        },
    ), // 8th Wonder, Spanish
    (0x004ae96c, A::FilterKeep(0x005671b8)), // 8th Wonder, Spanish
    (
        0x004ae978,
        A::FilterToggle {
            flags: 0x005671b8,
            button: 13,
        },
    ), // 8th Wonder, Spanish
    (0x004af26b, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af277,
        A::FilterToggle {
            flags: 0x00569390,
            button: 0,
        },
    ), // the Saga
    (0x004af27c, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af288,
        A::FilterToggle {
            flags: 0x00569390,
            button: 1,
        },
    ), // the Saga
    (0x004af28d, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af299,
        A::FilterToggle {
            flags: 0x00569390,
            button: 2,
        },
    ), // the Saga
    (0x004af29b, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2a7,
        A::FilterToggle {
            flags: 0x00569390,
            button: 3,
        },
    ), // the Saga
    (0x004af2a9, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2b5,
        A::FilterToggle {
            flags: 0x00569390,
            button: 4,
        },
    ), // the Saga
    (0x004af2b7, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2c3,
        A::FilterToggle {
            flags: 0x00569390,
            button: 5,
        },
    ), // the Saga
    (0x004af2c5, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2d1,
        A::FilterToggle {
            flags: 0x00569390,
            button: 6,
        },
    ), // the Saga
    (0x004af2d3, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2df,
        A::FilterToggle {
            flags: 0x00569390,
            button: 7,
        },
    ), // the Saga
    (0x004af2e1, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2ed,
        A::FilterToggle {
            flags: 0x00569390,
            button: 8,
        },
    ), // the Saga
    (0x004af2ef, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af2fb,
        A::FilterToggle {
            flags: 0x00569390,
            button: 11,
        },
    ), // the Saga
    (0x004af2fd, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af309,
        A::FilterToggle {
            flags: 0x00569390,
            button: 12,
        },
    ), // the Saga
    (0x004af30b, A::FilterKeep(0x00569390)), // the Saga
    (
        0x004af317,
        A::FilterToggle {
            flags: 0x00569390,
            button: 13,
        },
    ), // the Saga
    (0x004b0281, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b028d,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 0,
        },
    ), // 8th Wonder
    (0x004b0292, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b029e,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 1,
        },
    ), // 8th Wonder
    (0x004b02a3, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02af,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 2,
        },
    ), // 8th Wonder
    (0x004b02b1, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02bd,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 3,
        },
    ), // 8th Wonder
    (0x004b02bf, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02cb,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 4,
        },
    ), // 8th Wonder
    (0x004b02cd, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02d9,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 5,
        },
    ), // 8th Wonder
    (0x004b02db, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02e7,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 6,
        },
    ), // 8th Wonder
    (0x004b02e9, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b02f5,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 7,
        },
    ), // 8th Wonder
    (0x004b02f7, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b0303,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 8,
        },
    ), // 8th Wonder
    (0x004b0305, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b0311,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 11,
        },
    ), // 8th Wonder
    (0x004b0313, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b031f,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 12,
        },
    ), // 8th Wonder
    (0x004b0321, A::FilterKeep(0x005691e8)), // 8th Wonder
    (
        0x004b032d,
        A::FilterToggle {
            flags: 0x005691e8,
            button: 13,
        },
    ), // 8th Wonder
    (0x004b7159, A::Shortcuts), // Northland
    (0x004baae8, A::Shortcuts), // 8th Wonder, Spanish
    (0x004bb483, A::Shortcuts), // the Saga
    (0x004bc707, A::Shortcuts), // 8th Wonder
    (0x004c04d0, A::ByTen),    // 8th Wonder, Spanish
    (0x004c0e51, A::ByTen),    // the Saga
    (0x004c1f14, A::ByTen),    // 8th Wonder
    (0x004c8275, A::Guaranteed), // Cultures 2
    (0x004c827e, A::Guaranteed), // Cultures 2
    (0x004c828a, A::Guaranteed), // Cultures 2
    (0x004cb11a, A::Breathe(0x004e8054)), // Cultures 2
    (0x004d71e0, A::Guaranteed), // Northland
    (0x004d71e9, A::Guaranteed), // Northland
    (0x004d71f2, A::Guaranteed), // Northland
    (0x004d9b67, A::Breathe(0x004ed05c)), // Northland
    (0x004db66e, A::Guaranteed), // 8th Wonder, Spanish
    (0x004db677, A::Guaranteed), // 8th Wonder, Spanish
    (0x004db680, A::Guaranteed), // 8th Wonder, Spanish
    (0x004dcfc6, A::Guaranteed), // the Saga
    (0x004dcfcf, A::Guaranteed), // the Saga
    (0x004dcfd8, A::Guaranteed), // the Saga
    (0x004dd77b, A::Guaranteed), // 8th Wonder
    (0x004dd784, A::Guaranteed), // 8th Wonder
    (0x004dd790, A::Guaranteed), // 8th Wonder
    (0x004ddfdb, A::Breathe(0x004f105c)), // 8th Wonder, Spanish
    (0x004df939, A::Breathe(0x004f305c)), // the Saga
    (0x004e010d, A::Breathe(0x004f3068)), // 8th Wonder
    (0x004e74c6, A::Tributes { default: 10 }), // Cultures 2
    (0x004ec285, A::Tributes { default: 40 }), // Northland
    (0x004f0705, A::Tributes { default: 40 }), // 8th Wonder, Spanish
    (0x004f2085, A::Tributes { default: 40 }), // the Saga
    (0x004f2896, A::Tributes { default: 40 }), // 8th Wonder
];

/// The key handling of each build.
pub const KEYS: [Keys; 5] = [
    // the Saga
    Keys {
        hook: 0x004bb483,
        input: 0x005695b8,
        player: 0x00569274,
        array: 0x00510bd8,
        count: 0x00510bdc,
        stride: 0x00000c58,
        selected: 0x004b626e,
        select: 0x004b4fd3,
        select_add: 0x004b5049,
        unselect: 0x004b5a5e,
        soldier: 0x0042c6bc,
        female: 0x0042c5df,
        adult: 0x0042c628,
    },
    // Northland
    Keys {
        hook: 0x004b7159,
        input: 0x00562fb0,
        player: 0x00562c6c,
        array: 0x0050a600,
        count: 0x0050a604,
        stride: 0x00000b88,
        selected: 0x004b230d,
        select: 0x004b1072,
        select_add: 0x004b10e8,
        unselect: 0x004b1afd,
        soldier: 0x004296dc,
        female: 0x004295ff,
        adult: 0x00429648,
    },
    // 8th Wonder
    Keys {
        hook: 0x004bc707,
        input: 0x00569410,
        player: 0x005690cc,
        array: 0x00510a00,
        count: 0x00510a04,
        stride: 0x00000c58,
        selected: 0x004b7442,
        select: 0x004b6115,
        select_add: 0x004b618b,
        unselect: 0x004b6bb0,
        soldier: 0x0042c62b,
        female: 0x0042c54e,
        adult: 0x0042c597,
    },
    // 8th Wonder, Spanish
    Keys {
        hook: 0x004baae8,
        input: 0x005673e0,
        player: 0x0056709c,
        array: 0x0050ea00,
        count: 0x0050ea04,
        stride: 0x00000c58,
        selected: 0x004b58f1,
        select: 0x004b4656,
        select_add: 0x004b46cc,
        unselect: 0x004b50e1,
        soldier: 0x0042be1a,
        female: 0x0042bd3d,
        adult: 0x0042bd86,
    },
    // Cultures 2
    Keys {
        hook: 0x004aa5a1,
        input: 0x00558690,
        player: 0x00558354,
        array: 0x00508040,
        count: 0x00508044,
        stride: 0x00000b88,
        selected: 0x004a5832,
        select: 0x004a4518,
        select_add: 0x004a458e,
        unselect: 0x004a4fb3,
        soldier: 0x004264d1,
        female: 0x004263f4,
        adult: 0x0042643d,
    },
];
