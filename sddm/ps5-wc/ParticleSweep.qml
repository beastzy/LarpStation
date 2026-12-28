import QtQuick
import "controller" as Input

Input.IntroParticles {
    elapsed: parent ? parent.elapsed : 0
}
