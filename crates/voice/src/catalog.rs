//! The models a machine can download: Whisper for whisper.cpp, pinned to a revision of
//! Hugging Face's copy with each file's size and SHA-256, and Whisper for WhisperKit, which Apple's
//! clients run before macOS and iOS 26.

/// One file of a model, with what it must hash to.
pub struct ModelFile {
    /// Its path inside the model's folder; empty for a model of one file.
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// Where it is, when it isn't in the model's repository.
    pub from: Option<&'static str>,
}

pub struct Model {
    /// The folder it is kept in.
    pub id: &'static str,
    pub name: &'static str,
    /// BCP 47 codes; empty for every language Whisper knows.
    pub languages: &'static [&'static str],
    /// Where its files are, with their paths after it.
    pub url: &'static str,
    pub files: &'static [ModelFile],
    /// What runs: the one file, or the folder of the files.
    pub entry: &'static str,
}

impl Model {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }
}

/// The model a machine selects until the user picks another.
pub const DEFAULT: &str = "large-v3-turbo";

const GGML: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";

const fn ggml(
    id: &'static str,
    name: &'static str,
    english: bool,
    entry: &'static str,
    files: &'static [ModelFile],
) -> Model {
    let languages: &[&str] = if english { &["en"] } else { &[] };
    Model { id, name, languages, url: GGML, files, entry }
}

/// Whisper for whisper.cpp, smallest first.
pub const GGML_MODELS: &[Model] = &[
    ggml(
        "tiny",
        "Whisper Tiny",
        false,
        "ggml-tiny.bin",
        &[file("", 77691713, "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21")],
    ),
    ggml(
        "tiny.en",
        "Whisper Tiny (English)",
        true,
        "ggml-tiny.en.bin",
        &[file("", 77704715, "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f")],
    ),
    ggml(
        "base",
        "Whisper Base",
        false,
        "ggml-base.bin",
        &[file("", 147951465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe")],
    ),
    ggml(
        "base.en",
        "Whisper Base (English)",
        true,
        "ggml-base.en.bin",
        &[file("", 147964211, "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002")],
    ),
    ggml(
        "small",
        "Whisper Small",
        false,
        "ggml-small-q5_1.bin",
        &[file("", 190085487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb")],
    ),
    ggml(
        "small.en",
        "Whisper Small (English)",
        true,
        "ggml-small.en-q5_1.bin",
        &[file("", 190098681, "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30")],
    ),
    ggml(
        "medium",
        "Whisper Medium",
        false,
        "ggml-medium-q5_0.bin",
        &[file("", 539212467, "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f")],
    ),
    ggml(
        "medium.en",
        "Whisper Medium (English)",
        true,
        "ggml-medium.en-q5_0.bin",
        &[file("", 539225533, "76733e26ad8fe1c7a5bf7531a9d41917b2adc0f20f2e4f5531688a8c6cd88eb0")],
    ),
    ggml(
        "large-v3",
        "Whisper Large v3",
        false,
        "ggml-large-v3-q5_0.bin",
        &[file("", 1081140203, "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1")],
    ),
    ggml(
        "large-v3-turbo",
        "Whisper Large v3 Turbo",
        false,
        "ggml-large-v3-turbo-q5_0.bin",
        &[file("", 574041195, "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2")],
    ),
    ggml(
        "large-v3-turbo-q8",
        "Whisper Large v3 Turbo (8-bit)",
        false,
        "ggml-large-v3-turbo-q8_0.bin",
        &[file("", 874188075, "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1")],
    ),
];

/// Whisper large-v3-turbo compiled for Core ML, quantized to 632 MB, as WhisperKit runs it.
pub const WHISPERKIT_TURBO: Model = Model {
    id: "whisperkit-large-v3-turbo",
    name: "Whisper Large v3 Turbo",
    languages: &[],
    url: "https://huggingface.co/argmaxinc/whisperkit-coreml/resolve/0f63a7800b00dd0226abd051b906c246e1907482/",
    entry: "openai_whisper-large-v3-v20240930_turbo_632MB",
    files: &[
        file(
            "AudioEncoder.mlmodelc/analytics/coremldata.bin",
            243,
            "0dd9f529c744ed3c6be67f699588f7aadc4f366b5b7301dc31bd3f199944fbcc",
        ),
        file(
            "AudioEncoder.mlmodelc/coremldata.bin",
            348,
            "ffa9eb76e8e9d9be75a4d527e5249e61d67fd43081c5aa110fd24efa6c8c5ea3",
        ),
        file(
            "AudioEncoder.mlmodelc/metadata.json",
            1974,
            "2cd0538f90a012de3f07d38669026d527490eff1dcfd2479a81c48206a90f0a2",
        ),
        file(
            "AudioEncoder.mlmodelc/model.mil",
            7589739,
            "ef5a252831e61bb91d6547fe1add3d0658895b518d47d70004322b40a2192668",
        ),
        file(
            "AudioEncoder.mlmodelc/weights/weight.bin",
            421968768,
            "e4740fa28ed65907af754af893dfce98473fafb84dd8d718ad346985fe7678c1",
        ),
        file(
            "MelSpectrogram.mlmodelc/analytics/coremldata.bin",
            243,
            "c5be419f8622083ac7046306400643539f0e7577c843448c36defc090d41e7ce",
        ),
        file(
            "MelSpectrogram.mlmodelc/coremldata.bin",
            329,
            "98efa1e351b759e078c4044668926d32bee886caf7596ae897e08e21da45565a",
        ),
        file(
            "MelSpectrogram.mlmodelc/metadata.json",
            1850,
            "2bc552e09a6f124d9e6c178dd1a6979e010206acb26308b2224887c9dcbeb35f",
        ),
        file(
            "MelSpectrogram.mlmodelc/model.mil",
            10143,
            "c270b95b5f81d7f7d0b8a3e8f991d4e5812a37cad29349868a35b91f3a6a4463",
        ),
        file(
            "MelSpectrogram.mlmodelc/weights/weight.bin",
            373376,
            "009d9fb8f6b589accfa08cebf1c712ef07c3405229ce3cfb3a57ee033c9d8a49",
        ),
        file(
            "TextDecoder.mlmodelc/analytics/coremldata.bin",
            243,
            "4b5119bdc621c3c494f63846dc3ed43852e88826fc3b6345d42272d4b7e67724",
        ),
        file(
            "TextDecoder.mlmodelc/coremldata.bin",
            633,
            "605dad4099a82cf2c7afe93e6d8e322f1c16d4160ab27bd017ec2517b81c1bdd",
        ),
        file(
            "TextDecoder.mlmodelc/metadata.json",
            4924,
            "e3ce6d83884552ffcc2c34799e8e1211dcda59f1aaea5a79bf988c6cd16abbf0",
        ),
        file(
            "TextDecoder.mlmodelc/model.mil",
            217177,
            "ebaf8566f367b6465276c3ed57bb99063888fa955b67828585bf19db24c85f56",
        ),
        file(
            "TextDecoder.mlmodelc/weights/weight.bin",
            203199860,
            "d69700903d518ada33170ab77faaaf464496fb9ff65752c6d5a6109aa2fb02db",
        ),
        file(
            "TextDecoderContextPrefill.mlmodelc/analytics/coremldata.bin",
            243,
            "97639d36c7b137ea51c3c39b175911788f4d4a601ab03cd67a4b14164c3145e1",
        ),
        file(
            "TextDecoderContextPrefill.mlmodelc/coremldata.bin",
            380,
            "2c159f5c862ec187092ea58e755d8c0b298952e22f3d75da023d7693c1c7389e",
        ),
        file(
            "TextDecoderContextPrefill.mlmodelc/metadata.json",
            2240,
            "eb88dc350fa6748a8bc3fa5fb10958152c138752ebbbac1824d2f99b4c9fc068",
        ),
        file(
            "TextDecoderContextPrefill.mlmodelc/model.mil",
            4092,
            "990ff5052fd817e28ba7c34d9d06d324c69c7c0630b6eaac9cfdf08329dbcb34",
        ),
        file(
            "TextDecoderContextPrefill.mlmodelc/weights/weight.bin",
            12288192,
            "1310070082639173e9d81508c5f220692d489e85655aa6883cc1c7506da7fcfd",
        ),
        file("config.json", 1149, "f01d83dd891791d6f12421c05d3ed8ebbe70866f10d6c9a7a7e80b558ce5a0f1"),
        file("generation_config.json", 2767, "7fbb053a023be11fbeccd8421811610308143daa93d9617c52aab4a0fa1491c6"),
        tokenizer("tokenizer.json", 2480617, "6d8cbd7cd0d8d5815e478dac67b85a26bbe77c1f5e0c6d76d1ce2abc0e5f21ca"),
        tokenizer("tokenizer_config.json", 282843, "844b642c73a91359722f47b35705f7174686df33d252695d8572cf9ac03a6389"),
    ],
};

const fn file(path: &'static str, size: u64, sha256: &'static str) -> ModelFile {
    ModelFile { path, size, sha256, from: None }
}

/// Whisper's tokenizer, which WhisperKit's models leave out, from OpenAI's own repository.
const fn tokenizer(path: &'static str, size: u64, sha256: &'static str) -> ModelFile {
    let from = "https://huggingface.co/openai/whisper-large-v3/resolve/06f233fe06e710322aca913c1bc4249a0d71fce1/";
    ModelFile { path, size, sha256, from: Some(from) }
}
