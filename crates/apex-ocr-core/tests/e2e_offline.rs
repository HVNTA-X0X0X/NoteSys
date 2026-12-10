use apex_ocr_core::models::{
    default_model_dir, download_handwriting_models, resolve_math_model_paths,
};
use apex_ocr_core::seq2seq::VisionSeq2SeqSession;

#[test]
#[ignore = "requires downloaded ONNX models in local model cache"]
fn verify_offline_math_and_handwriting() {
    unsafe {
        std::env::set_var("APEX_OCR_LOG", "1");
    }

    let dir = default_model_dir();
    let hw = download_handwriting_models(&dir, false).expect("download trocr-base-handwritten");

    let img_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/apex_ocr/handwriting_note.png");
    let full = image::open(&img_path).unwrap().to_rgb8();
    let crop = image::imageops::crop_imm(&full, 50, 55, 590, 65).to_image();

    let mut sess = VisionSeq2SeqSession::load(
        &hw.encoder_onnx,
        &hw.decoder_onnx,
        &hw.tokenizer_json,
        &hw.config_json,
        4,
        (2, 2, 1),
    )
    .unwrap();
    let out_hw = sess.generate(&crop, 32, false).unwrap();
    eprintln!("[e2e] trocr-base-handwritten out = {out_hw:?}");
    drop(sess);

    let math = resolve_math_model_paths(&dir);
    assert!(math.is_present());
    let mut msess = VisionSeq2SeqSession::load(
        &math.encoder_onnx,
        &math.decoder_onnx,
        &math.tokenizer_json,
        &math.config_json,
        4,
        (1, 2, 0),
    )
    .unwrap();
    let mpath = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/apex_ocr/complex_math.png");
    let mfull = image::open(&mpath).unwrap().to_rgb8();
    let mcrop1 = image::imageops::crop_imm(&mfull, 55, 115, 520, 65).to_image();
    let mout1 = msess.generate(&mcrop1, 96, true).unwrap();
    drop(msess);

    assert!(
        out_hw.to_ascii_lowercase().contains("meeting")
            && out_hw.to_ascii_lowercase().contains("thursday"),
        "expected handwritten line transcription, got: {out_hw:?}"
    );
    assert!(mout1.contains("\\int") && mout1.contains("\\infty") && mout1.contains("\\sqrt"));
}
