#include "theme.h"

#include "compositorlink.h"

namespace BitUI {

namespace {

QColor rgba(int r, int g, int b, double a = 1.0)
{
    return QColor::fromRgbF(r / 255.0, g / 255.0, b / 255.0, a);
}

} // namespace

Theme::Theme(CompositorLink *compositor, QObject *parent)
    : QObject(parent)
{
    const auto follow = [this, compositor] {
        const bool dark = compositor->theme() == QStringLiteral("dark");
        if (dark == m_dark) {
            return;
        }
        m_dark = dark;
        emit changed();
    };
    connect(compositor, &CompositorLink::themeChanged, this, follow);
    follow();
}

// The bar is a surface in front of the desktop, not a panel sitting on it:
// opaque enough to read white text on a white wallpaper, translucent enough
// that it is clearly in front of something.
QColor Theme::bar() const
{
    return m_dark ? rgba(0x1F, 0x1F, 0x21, 0.82) : rgba(0xF2, 0xF2, 0xF4, 0.82);
}

QColor Theme::hairline() const
{
    return m_dark ? rgba(0xFF, 0xFF, 0xFF, 0.10) : rgba(0x00, 0x00, 0x00, 0.10);
}

QColor Theme::label() const
{
    return m_dark ? rgba(0xFF, 0xFF, 0xFF, 0.85) : rgba(0x00, 0x00, 0x00, 0.85);
}

QColor Theme::secondaryLabel() const
{
    return m_dark ? rgba(0xEB, 0xEB, 0xF5, 0.60) : rgba(0x3C, 0x3C, 0x43, 0.60);
}

QColor Theme::hover() const
{
    return m_dark ? rgba(0xFF, 0xFF, 0xFF, 0.12) : rgba(0x00, 0x00, 0x00, 0.07);
}

QColor Theme::press() const
{
    return m_dark ? rgba(0xFF, 0xFF, 0xFF, 0.20) : rgba(0x00, 0x00, 0x00, 0.13);
}

QColor Theme::panel() const
{
    return m_dark ? rgba(0x2C, 0x2C, 0x2E, 0.94) : rgba(0xEC, 0xEC, 0xEC, 0.94);
}

QColor Theme::panelEdge() const
{
    return m_dark ? rgba(0x00, 0x00, 0x00, 0.50) : rgba(0x00, 0x00, 0x00, 0.14);
}

QColor Theme::tile() const
{
    return m_dark ? rgba(0x54, 0x54, 0x58, 0.70) : rgba(0xFF, 0xFF, 0xFF, 0.80);
}

QColor Theme::track() const
{
    return m_dark ? rgba(0xFF, 0xFF, 0xFF, 0.16) : rgba(0x00, 0x00, 0x00, 0.10);
}

QColor Theme::accent() const
{
    return rgba(0x00, 0x7A, 0xFF);
}

QColor Theme::accentLabel() const
{
    return rgba(0xFF, 0xFF, 0xFF);
}

// For a reading that is not a state but a problem: a battery about to run
// out, or a switch the session was not allowed to touch.
QColor Theme::warning() const
{
    return rgba(0xFF, 0x5F, 0x57);
}

} // namespace BitUI
