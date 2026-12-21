#include "cpp/helper.h"

#include <QClipboard>
#include <QColor>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QIcon>
#include <QPainter>
#include <QPixmap>
#include <QRect>
#include <QUrl>
#include <Qt>

void sg_copy_to_clipboard(const QString& text) {
    if (QClipboard* cb = QGuiApplication::clipboard()) {
        cb->setText(text);
    }
}

bool sg_open_local_path(const QString& path) {
    return QDesktopServices::openUrl(QUrl::fromLocalFile(path));
}

void sg_set_app_icon() {
    QPixmap pm(64, 64);
    pm.fill(QColor(0, 0, 0, 0));
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(QColor("#141821"));
    p.drawRoundedRect(QRect(2, 2, 60, 60), 14, 14);
    p.setBrush(QColor("#4f8cff"));
    p.drawRoundedRect(QRect(10, 12, 20, 40), 5, 5);
    p.setBrush(QColor("#22c55e"));
    p.drawRoundedRect(QRect(34, 12, 20, 40), 5, 5);
    p.end();
    QGuiApplication::setWindowIcon(QIcon(pm));
}

void sg_set_app_version(const QString& version) {
    QCoreApplication::setApplicationVersion(version);
}
