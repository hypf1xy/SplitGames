use cxx_qt_build::{CxxQtBuilder, QmlModule};

fn main() {
    println!("cargo:rerun-if-changed=cpp/helper.h");
    println!("cargo:rerun-if-changed=cpp/helper.cpp");

    CxxQtBuilder::new_qml_module(QmlModule::new("io.splitgames.ui").depends(["QtQml", "QtQml.Models"]).qml_files([
        "qml/Main.qml",
        "qml/PathField.qml",
        "qml/GameCard.qml",
        "qml/LayoutPreview.qml",
        "qml/LibraryPage.qml",
        "qml/EditorPage.qml",
        "qml/ManagerPage.qml",
        "qml/PadsPage.qml",
        "qml/SystemPage.qml",
        "qml/SettingsPage.qml",
        "qml/LogDrawer.qml",
    ]))
    .qt_module("Gui")
    .files(["src/bridge.rs", "src/models.rs"])
    .cpp_file("cpp/helper.cpp")
    .build();
}
