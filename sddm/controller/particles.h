#pragma once

#include <QPainter>
#include <QSGTextureMaterial>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGTexture>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <memory>

// The greeter supplies the same clock used by the warning and profile reveal.
// Evaluate positions directly at presentation time, including after a skipped
// frame. No movie decoder, timer, or per-particle QML bindings.
class IntroParticles : public QQuickItem {
    Q_OBJECT
    Q_PROPERTY(qreal elapsed READ elapsed WRITE setElapsed NOTIFY elapsedChanged)

public:
    explicit IntroParticles(QQuickItem *parent = nullptr) : QQuickItem(parent) {
        setFlag(ItemHasContents);
    }
    qreal elapsed() const { return seconds; }
    void setElapsed(qreal value) {
        if (value == seconds) return;
        const auto previous = seconds;
        seconds = value;
        if (value >= 9.9 || previous >= 9.9) update();
        emit elapsedChanged();
    }
signals:
    void elapsedChanged();

private:
    qreal seconds = 0;
    static constexpr int cell = 32, levels = 64, colors = 5;
    static constexpr int mist = 10, sparks = 1160, count = mist + sparks;
    static constexpr float tau = 6.28318531f;

    static float ramp(float t, float lo, float hi) {
        const float p = std::clamp((t - lo) / (hi - lo), 0.f, 1.f);
        return p * p * (3 - 2 * p);
    }

    // One premultiplied atlas shared by all the particles. Square-law opacity
    // gives the faintest sparks extra levels when fading to black.
    static QImage atlas() {
        const QRgb palette[] = {0xfff8faff, 0xffffefbf, 0xffffb674, 0xffda896b, 0xff97bbbd};
        QImage image(cell * levels, cell * colors * 2, QImage::Format_ARGB32_Premultiplied);
        for (int y = 0; y < cell; ++y) {
            for (int x = 0; x < cell; ++x) {
                const float dx = (2 * x + 1.f) / cell - 1;
                const float dy = (2 * y + 1.f) / cell - 1;
                const float r = std::sqrt(dx * dx + dy * dy);
                for (int row = 0; row < colors * 2; ++row) {
                    const QRgb color = palette[row % colors];
                    const float core = row < colors ? 1 - ramp(r, .12f, .46f)
                                                    : 1 - ramp(r, .24f, .85f);
                    const float alpha = .78f * core + .22f * (1 - ramp(r, 0, .98f));
                    auto *line = reinterpret_cast<QRgb *>(image.scanLine(row * cell + y));
                    for (int i = 0; i < levels; ++i) {
                        const float level = float(i) / (levels - 1);
                        const int a = int(255 * alpha * level * level + .5f);
                        line[cell * i + x] = qPremultiply(qRgba(qRed(color), qGreen(color), qBlue(color), a));
                    }
                }
            }
        }
        return image;
    }

    struct Spark {
        float x, y, depth, phase, intensity;
        int color;
    };

    struct Field : QSGNode {
        std::array<Spark, count> points;
        QImage sprites = atlas();
        std::unique_ptr<QSGTexture> texture;
        QSGGeometryNode *batch = nullptr;
        QSGImageNode *software = nullptr;

        explicit Field(QQuickWindow *window) {
            // Fixed seeds keep the field aligned on multiple displays.
            uint32_t seed = 0x534459;
            auto random = [&seed]() {
                seed = seed * 1664525u + 1013904223u;
                return (seed >> 8) * (1.f / 16777216.f);
            };
            for (auto &p : points) {
                const float z = random();
                p = {random(), random(), z * z * z, tau * random(), random(), int(random() * 4)};
            }

            // The raster backend cannot draw custom scene-graph geometry.
            if (window->rendererInterface()->graphicsApi() == QSGRendererInterface::Software)
                return;
            texture.reset(window->createTextureFromImage(sprites));
            if (!texture) return;
            batch = new QSGGeometryNode;
            auto *material = new QSGTextureMaterial;
            material->setTexture(texture.get());
            material->setFiltering(QSGTexture::Linear);
            batch->setMaterial(material);
            batch->setFlag(OwnsMaterial);
            auto *mesh = new QSGGeometry(QSGGeometry::defaultAttributes_TexturedPoint2D(),
                                         4 * count, 6 * count);
            mesh->setDrawingMode(QSGGeometry::DrawTriangles);
            mesh->setVertexDataPattern(QSGGeometry::StreamPattern);
            auto *indices = mesh->indexDataAsUShort();
            for (int i = 0; i < count; ++i)
                for (int corner : {0, 1, 2, 2, 1, 3})
                    *indices++ = 4 * i + corner;
            batch->setGeometry(mesh);
            batch->setFlag(OwnsGeometry);
            appendChildNode(batch);
        }

        ~Field() override {
            delete batch;
            delete software;
        }

        void present(QQuickWindow *window, const QImage &pixels, const QRectF &rect) {
            if (batch) {
                batch->geometry()->markVertexDataDirty();
                batch->markDirty(DirtyGeometry);
                return;
            }
            // A single dirty rectangle avoids the quadratic cost of merging
            // hundreds of overlapping regions on a software-rendered greeter.
            std::unique_ptr<QSGTexture> next(window->createTextureFromImage(pixels));
            if (!next) return;
            if (!software) {
                software = window->createImageNode();
                software->setFiltering(QSGTexture::Linear);
                appendChildNode(software);
            }
            software->setTexture(next.get());
            texture.swap(next);
            software->setRect(rect);
        }
    };

    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override {
        auto *field = old ? static_cast<Field *>(old) : new Field(window());
        const float t = float(seconds), w = float(width()), h = float(height());
        if (w <= 0 || h <= 0) {
            delete field;
            return nullptr;
        }
        auto *vertices = field->batch ? field->batch->geometry()->vertexDataAsTexturedPoint2D() : nullptr;
        QPainter painter;
        QImage pixels;
        if (!vertices) {
            const float scale = std::min({1.f, 1920.f / w, 1080.f / h});
            pixels = QImage(std::max(1, int(w * scale)), std::max(1, int(h * scale)),
                            QImage::Format_ARGB32_Premultiplied);
            pixels.fill(Qt::transparent);
            painter.begin(&pixels);
            painter.setRenderHint(QPainter::SmoothPixmapTransform);
            painter.scale(pixels.width() / w, pixels.height() / h);
        }
        auto place = [&](int i, float x, float y, float size, int row, float alpha) {
            const float radius = size * h / 2160.f;
            x *= w;
            y *= h;
            if (alpha < .002f || x < -radius || x > w + radius || y < -radius || y > h + radius) {
                if (vertices)
                    for (int j = 0; j < 4; ++j) vertices[4 * i + j].set(0, 0, 0, 0);
                return;
            }
            const int level = int((levels - 1) * std::sqrt(std::min(1.f, alpha)) + .5f);
            if (vertices) {
                const float u = float(level) / levels, v = float(row) / (2 * colors);
                constexpr float du = 1.f / levels, dv = 1.f / (2 * colors);
                auto *quad = vertices + 4 * i;
                quad[0].set(x - radius, y - radius, u, v);
                quad[1].set(x + radius, y - radius, u + du, v);
                quad[2].set(x - radius, y + radius, u, v + dv);
                quad[3].set(x + radius, y + radius, u + du, v + dv);
            } else {
                painter.drawImage(QRectF(x - radius, y - radius, radius * 2, radius * 2),
                                  field->sprites, QRectF(level * cell, row * cell, cell, cell));
            }
        };
        const float fog = ramp(t, 9.93f, 10.48f) * (1 - ramp(t, 10.53f, 11.f));
        const float burst = ramp(t, 10.42f, 10.81f);
        const float rush = 1 - ramp(t, 10.86f, 11.72f);
        const float time = std::max(0.f, t - 10.35f);
        const float drift = std::exp(-1.85f * time);
        const float settle = ramp(t, 11.12f, 14.3f);
        const float fade = 1 - ramp(t, 13.35f, 17.68f);
        for (int i = 0; i < count; ++i) {
            const auto &p = field->points[i];
            if (i < mist) {
                place(i, .45f + (p.x - .5f) * (.46f + time), p.y,
                      220 + 480 * drift, colors + 4, .054f * fog);
                continue;
            }
            // A rotating cloud crosses the camera. Near specks travel faster
            // and soften out of focus as the camera eases to a stop.
            const float z = p.depth;
            const float swing = drift * (1.1f + z * 1.4f);
            const float angle = p.phase + swing;
            const float x = .5f + (p.x - .5f) * (1.18f - .36f * drift)
                + (.08f + .35f * z) * std::sin(angle) - .32f * drift
                + .011f * std::sin(t + p.phase);
            const float y = .5f + (p.y - .5f) * (1.25f - .33f * drift)
                + (.12f + .41f * z) * std::cos(angle)
                + .013f * std::sin(.72f * t + p.phase);
            const float close = ramp(z, .52f, 1.f);
            const float size = 4 + 14 * z + close * (24 + 42 * rush);
            const float pulse = .55f + .45f * std::sin(p.phase + t * (1.4f + z * 1.8f));
            const float light = p.intensity * p.intensity * (.29f + 1.18f * pulse);
            const float alpha = burst * fade * light * (1 - .74f * settle) * (1 - .64f * close);
            place(i, x, y, size, p.color + (z > .53f ? colors : 0), alpha);
        }
        if (painter.isActive()) painter.end();
        field->present(window(), pixels, boundingRect());
        return field;
    }
};
