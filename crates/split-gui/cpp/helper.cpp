#include "cpp/helper.h"

#include <QClipboard>
#include <QColor>
#include <QCoreApplication>
#include <QDesktopServices>
#include <QGuiApplication>
#include <QIcon>
#include <QKeyCombination>
#include <QKeySequence>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPixmap>
#include <QPointF>
#include <QPolygonF>
#include <QRectF>
#include <QUrl>
#include <Qt>

void sg_copy_to_clipboard(const QString& text) {
    if (QClipboard* cb = QGuiApplication::clipboard()) {
        cb->setText(text);
    }
}

bool sg_open_local_path(const QString& path) {
    if (path.isEmpty() || path.contains(QChar(0))) {
        return false;
    }
    QUrl url = QUrl::fromLocalFile(path);
    if (!url.isLocalFile()) {
        return false;
    }
    return QDesktopServices::openUrl(url);
}

void sg_set_app_icon() {
    constexpr int S = 128;
    QPixmap pm(S, S);
    pm.fill(Qt::transparent);

    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);

    QPainterPath clip;
    clip.addRoundedRect(QRectF(8.0, 8.0, 112.0, 112.0), 28.0, 28.0);
    p.setClipPath(clip);

    p.setPen(Qt::NoPen);
    QPolygonF upperLeft;
    upperLeft << QPointF(0.0, 0.0) << QPointF(S, 0.0) << QPointF(0.0, S);
    p.setBrush(QColor("#F0F1F4"));
    p.drawPolygon(upperLeft);

    QPolygonF lowerRight;
    lowerRight << QPointF(S, 0.0) << QPointF(S, S) << QPointF(0.0, S);
    p.setBrush(QColor("#EBC3A6"));
    p.drawPolygon(lowerRight);

    QPen gap(QColor("#111214"), 6.4, Qt::SolidLine, Qt::FlatCap, Qt::MiterJoin);
    p.setPen(gap);
    p.drawLine(QPointF(0.0, S * 0.5), QPointF(S, S * 0.5));
    p.drawLine(QPointF(S * 0.5, 0.0), QPointF(S * 0.5, S * 0.5));
    p.drawLine(QPointF(0.0, S), QPointF(S, 0.0));
    p.end();

    QGuiApplication::setWindowIcon(QIcon(pm));
}

void sg_set_app_version(const QString& version) {
    QCoreApplication::setApplicationVersion(version);
}

QString sg_format_key_sequence(int key, int modifiers) {
    if (key == 0 || key == Qt::Key_unknown) {
        return QString();
    }
    switch (key) {
    case Qt::Key_Shift:
    case Qt::Key_Control:
    case Qt::Key_Meta:
    case Qt::Key_Alt:
    case Qt::Key_AltGr:
    case Qt::Key_CapsLock:
    case Qt::Key_NumLock:
    case Qt::Key_ScrollLock:
    case Qt::Key_Super_L:
    case Qt::Key_Super_R:
    case Qt::Key_Hyper_L:
    case Qt::Key_Hyper_R:
        return QString();
    case Qt::Key_Backtab:
        key = Qt::Key_Tab;
        break;
    default:
        break;
    }

    const Qt::KeyboardModifiers mods =
        Qt::KeyboardModifiers(modifiers) & (Qt::ControlModifier | Qt::AltModifier | Qt::ShiftModifier | Qt::MetaModifier);
    const bool has_cmd_mod =
        mods.testFlag(Qt::ControlModifier) || mods.testFlag(Qt::AltModifier) || mods.testFlag(Qt::MetaModifier);
    const bool is_fn = (key >= Qt::Key_F1 && key <= Qt::Key_F35);
    if (!has_cmd_mod && !is_fn) {
        return QString();
    }

    const QKeySequence seq(QKeyCombination(mods, static_cast<Qt::Key>(key)));
    return seq.toString(QKeySequence::PortableText);
}
