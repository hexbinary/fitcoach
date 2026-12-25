//! Running the models, with tiny invented ones.
#![cfg(feature = "tiny")]

use fitcoach_meaning::{MeaningError, ORDER_FILES, Order, VECTOR_FILES, Vectors, tiny};

fn texts() -> Vec<String> {
    let texts = [
        "slow squats",
        "heat",
        "",
        "a race in the hills",
        "ünïcode 5.60 <",
    ];
    // More than there are workers, so they finish in another order.
    texts
        .iter()
        .cycle()
        .take(43)
        .map(|t| (*t).to_owned())
        .collect()
}

#[test]
fn each_text_gets_its_own_vector_of_length_one() {
    let tmp = tempfile::tempdir().unwrap();
    tiny::vectors(tmp.path()).unwrap();
    let model = Vectors::open(tmp.path()).unwrap();
    let texts = texts();
    let vectors = model.of(&texts).unwrap();
    assert_eq!(vectors.len(), texts.len());
    for (text, vector) in texts.iter().zip(&vectors) {
        let length: f32 = vector.iter().map(|x| x * x).sum();
        assert!((length - 1.0).abs() < 1e-5, "{length}");
        // The same as when it is read alone.
        assert_eq!(&model.of(std::slice::from_ref(text)).unwrap()[0], vector);
    }
    assert_ne!(vectors[0], vectors[1]);
    assert_eq!(model.of(&[]).unwrap(), Vec::<Vec<f32>>::new());
}

#[test]
fn a_text_that_is_too_long_is_cut_not_refused() {
    let tmp = tempfile::tempdir().unwrap();
    tiny::order(tmp.path(), 0.0).unwrap();
    let long = "hills and heat ".repeat(2_000);
    let vectors = Vectors::open(tmp.path()).unwrap();
    assert_eq!(vectors.of(std::slice::from_ref(&long)).unwrap().len(), 1);
    let order = Order::open(tmp.path()).unwrap();
    assert_eq!(
        order.of(&long, std::slice::from_ref(&long)).unwrap().len(),
        1
    );
}

#[test]
fn scores_keep_the_order_of_the_passages() {
    let tmp = tempfile::tempdir().unwrap();
    tiny::order(tmp.path(), 5.0).unwrap();
    let model = Order::open(tmp.path()).unwrap();
    let passages = texts();
    let scores = model.of("what helps", &passages).unwrap();
    for (passage, score) in passages.iter().zip(&scores) {
        let alone = model
            .of("what helps", std::slice::from_ref(passage))
            .unwrap();
        assert!((alone[0] - score).abs() < 1e-6);
        assert!((score - 5.0).abs() < 1.0, "{score}");
    }
    assert!((scores[0] - scores[1]).abs() > 1e-6);
}

#[test]
fn a_missing_or_broken_file_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    tiny::order(tmp.path(), 0.0).unwrap();
    for file in ORDER_FILES {
        let path = tmp.path().join(file);
        let there = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let missing = Order::open(tmp.path()).unwrap_err();
        assert!(matches!(&missing, MeaningError::File(at, _) if *at == path));
        std::fs::write(&path, &there[..there.len() / 2]).unwrap();
        assert!(matches!(
            Order::open(tmp.path()).unwrap_err(),
            MeaningError::Model(..)
        ));
        std::fs::write(&path, there).unwrap();
    }
    assert!(VECTOR_FILES.iter().all(|file| ORDER_FILES.contains(file)));
    Order::open(tmp.path()).unwrap();
}
