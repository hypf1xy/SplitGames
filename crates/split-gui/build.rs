use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

const SINGLETON_QML: [&str; 2] = ["qml/Theme.qml", "qml/I18n.qml"];

const COMPONENT_QML: [&str; 29] = [
    "qml/components/SgIcon.qml",
    "qml/components/SgToolTip.qml",
    "qml/components/SgInfoTip.qml",
    "qml/components/SgButton.qml",
    "qml/components/SgCheck.qml",
    "qml/components/SgTextField.qml",
    "qml/components/SgComboBox.qml",
    "qml/components/SgSpinBox.qml",
    "qml/components/SgSettingRow.qml",
    "qml/components/SgSection.qml",
    "qml/components/SgSwitch.qml",
    "qml/components/SgQrCode.qml",
    "qml/components/WallpaperArt.qml",
    "qml/Main.qml",
    "qml/PathField.qml",
    "qml/GameCard.qml",
    "qml/LayoutPreview.qml",
    "qml/RecipeOptionsSection.qml",
    "qml/PerformanceBuilder.qml",
    "qml/TrustCard.qml",
    "qml/TrustUpdateDialog.qml",
    "qml/LibraryPage.qml",
    "qml/EditorPage.qml",
    "qml/ManagerPage.qml",
    "qml/PadsPage.qml",
    "qml/SystemPage.qml",
    "qml/SettingsPage.qml",
    "qml/LogDrawer.qml",
    "qml/FixesPage.qml",
];

fn main() {
    println!("cargo::rerun-if-changed=cpp/helper.h");
    println!("cargo::rerun-if-changed=cpp/helper.cpp");

    let mut qml_files = Vec::with_capacity(SINGLETON_QML.len() + COMPONENT_QML.len());
    for f in SINGLETON_QML {
        println!("cargo::rerun-if-changed={f}");
        qml_files.push(QmlFile::from(f).singleton(true));
    }
    for f in COMPONENT_QML {
        println!("cargo::rerun-if-changed={f}");
        qml_files.push(QmlFile::from(f));
    }

    CxxQtBuilder::new_qml_module(
        QmlModule::new("io.splitgames.ui")
            .version(1, 0)
            .depends(["QtQml", "QtQml.Models"])
            .qml_files(qml_files),
    )
    .qt_module("Gui")
    .files(["src/bridge.rs", "src/models.rs"])
    .cpp_file("cpp/helper.cpp")
    .build();
}
