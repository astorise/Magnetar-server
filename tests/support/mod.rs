//! A complete Hugging Face checkpoint, tiny and with made-up weights.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

pub const HIDDEN: usize = 8;
pub const VOCABULARY: [&str; 16] = [
    "<bos>", "<eos>", "hi", "h", "i", " ", "t", "e", "r", "wo", "ld", "!", "a", "b", "c", "d",
];

/// Writes a one-layer Qwen2 checkpoint whose tokenizer knows [`VOCABULARY`]
/// and whose chat template is the content of the messages.
pub fn write_checkpoint(directory: &Path) {
    fs::create_dir_all(directory).unwrap();
    let write = |name: &str, value: Value| {
        fs::write(directory.join(name), value.to_string()).unwrap();
    };
    write(
        "config.json",
        json!({
            "architectures": ["Qwen2ForCausalLM"], "model_type": "qwen2",
            "hidden_size": HIDDEN, "intermediate_size": HIDDEN, "num_hidden_layers": 1,
            "num_attention_heads": 2, "num_key_value_heads": 2, "head_dim": HIDDEN / 2,
            "vocab_size": VOCABULARY.len(), "rms_norm_eps": 1e-6, "rope_theta": 10000.0,
            "tie_word_embeddings": false, "torch_dtype": "float32",
            "bos_token_id": 0, "eos_token_id": 1
        }),
    );
    let special = |id: usize| {
        json!({"id": id, "content": VOCABULARY[id], "special": true, "single_word": false,
               "lstrip": false, "rstrip": false, "normalized": false})
    };
    let vocabulary: serde_json::Map<_, _> = VOCABULARY
        .iter()
        .enumerate()
        .map(|(id, token)| (token.to_string(), id.into()))
        .collect();
    write(
        "tokenizer.json",
        json!({
            "version": "1.0", "truncation": null, "padding": null,
            "added_tokens": [special(0), special(1)],
            "normalizer": null, "pre_tokenizer": null, "post_processor": null,
            "decoder": {"type": "Fuse"},
            "model": {"type": "WordLevel", "vocab": vocabulary, "unk_token": "h"}
        }),
    );
    write(
        "tokenizer_config.json",
        json!({
            "bos_token": "<bos>", "eos_token": "<eos>",
            "chat_template": "{% for message in messages %}{{ message.content }}{% endfor %}"
        }),
    );

    let square = vec![HIDDEN, HIDDEN];
    let mut tensors = vec![
        (
            "model.embed_tokens.weight".to_string(),
            vec![VOCABULARY.len(), HIDDEN],
        ),
        ("model.norm.weight".into(), vec![HIDDEN]),
        ("lm_head.weight".into(), vec![VOCABULARY.len(), HIDDEN]),
    ];
    for norm in ["input_layernorm", "post_attention_layernorm"] {
        tensors.push((format!("model.layers.0.{norm}.weight"), vec![HIDDEN]));
    }
    for projection in [
        "self_attn.q_proj",
        "self_attn.k_proj",
        "self_attn.v_proj",
        "self_attn.o_proj",
        "mlp.gate_proj",
        "mlp.up_proj",
        "mlp.down_proj",
    ] {
        tensors.push((
            format!("model.layers.0.{projection}.weight"),
            square.clone(),
        ));
    }
    let mut header = serde_json::Map::new();
    let mut data: Vec<u8> = Vec::new();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for (name, shape) in tensors {
        let start = data.len();
        for index in 0..shape.iter().product::<usize>() {
            // Xorshift: fixed values in [-0.5, 0.5].
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            // The special tokens score zero, so greedy text goes on.
            let special = name == "lm_head.weight" && index < 2 * HIDDEN;
            let value = if special {
                0.0
            } else {
                (state % 1000) as f32 / 1000.0 - 0.5
            };
            data.extend(value.to_le_bytes());
        }
        header.insert(
            name,
            json!({"dtype": "F32", "shape": shape, "data_offsets": [start, data.len()]}),
        );
    }
    let header = Value::Object(header).to_string().into_bytes();
    let mut file = (header.len() as u64).to_le_bytes().to_vec();
    file.extend(header);
    file.extend(data);
    fs::write(directory.join("model.safetensors"), file).unwrap();
}
