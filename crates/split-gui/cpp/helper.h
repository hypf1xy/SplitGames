#pragma once
#include <QString>

void sg_copy_to_clipboard(const QString& text);
bool sg_open_local_path(const QString& path);
void sg_set_app_icon();
void sg_set_app_version(const QString& version);
QString sg_format_key_sequence(int key, int modifiers);
