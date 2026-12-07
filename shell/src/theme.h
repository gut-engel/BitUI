// The two appearances, as the shell draws them.
//
// These are the same system colours the compositor paints its own window
// controls and dialogs with (`compositor/src/shell/controls/paint.rs`): the
// label colours, the window-chrome greys and the system blue, at the
// opacities the originals use. They are repeated rather than asked for over
// D-Bus because the bar needs colours the compositor has no use for — the
// bar's own translucency, a menu's highlight — and a protocol for a palette
// would still leave those here. Which of the two is in force is *not*
// repeated: that comes from the compositor (`CompositorLink::theme`), so the
// bar and the window controls can never disagree about it.
#pragma once

#include <QColor>
#include <QObject>

namespace BitUI {

class CompositorLink;

class Theme : public QObject
{
    Q_OBJECT

    Q_PROPERTY(bool dark READ dark NOTIFY changed)

    // The bar itself: translucent, so the desktop shows through it as it
    // does on the desktop BitUI's look is drawn from.
    Q_PROPERTY(QColor bar READ bar NOTIFY changed)
    Q_PROPERTY(QColor hairline READ hairline NOTIFY changed)

    // Text, at the two weights the system uses for primary and secondary.
    Q_PROPERTY(QColor label READ label NOTIFY changed)
    Q_PROPERTY(QColor secondaryLabel READ secondaryLabel NOTIFY changed)

    // A menu title or status item under the pointer, and pressed.
    Q_PROPERTY(QColor hover READ hover NOTIFY changed)
    Q_PROPERTY(QColor press READ press NOTIFY changed)

    // The Control Centre and the menus it shares a look with.
    Q_PROPERTY(QColor panel READ panel NOTIFY changed)
    Q_PROPERTY(QColor panelEdge READ panelEdge NOTIFY changed)
    Q_PROPERTY(QColor tile READ tile NOTIFY changed)
    Q_PROPERTY(QColor track READ track NOTIFY changed)

    Q_PROPERTY(QColor accent READ accent NOTIFY changed)
    Q_PROPERTY(QColor accentLabel READ accentLabel NOTIFY changed)
    Q_PROPERTY(QColor warning READ warning NOTIFY changed)

public:
    explicit Theme(CompositorLink *compositor, QObject *parent = nullptr);

    bool dark() const { return m_dark; }

    QColor bar() const;
    QColor hairline() const;
    QColor label() const;
    QColor secondaryLabel() const;
    QColor hover() const;
    QColor press() const;
    QColor panel() const;
    QColor panelEdge() const;
    QColor tile() const;
    QColor track() const;
    QColor accent() const;
    QColor accentLabel() const;
    QColor warning() const;

signals:
    void changed();

private:
    bool m_dark = false;
};

} // namespace BitUI
