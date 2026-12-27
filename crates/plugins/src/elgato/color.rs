// SPDX-FileCopyrightText: 2026 Arne K.
// SPDX-License-Identifier: EUPL-1.2

//! Colors as layouts write them: names, `#rrggbb`, and gradients like `0:#ff0000,1:yellow`.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    /// `#rrggbb`
    rgb: (u8, u8, u8),
    alpha: f32,
}

impl Color {
    pub const WHITE: Self = Self {
        rgb: (255, 255, 255),
        alpha: 1.0,
    };

    pub fn read(text: &str) -> Option<Self> {
        let [red, green, blue, alpha] = csscolorparser::parse(text.trim()).ok()?.to_rgba8();
        Some(Self {
            rgb: (red, green, blue),
            alpha: f32::from(alpha) / 255.0,
        })
    }

    pub fn rgb(self) -> String {
        let (red, green, blue) = self.rgb;
        format!("#{red:02x}{green:02x}{blue:02x}")
    }

    pub fn alpha(self) -> f32 {
        self.alpha
    }

    /// `#rrggbbaa`, with the opacity of the thing that has this color.
    pub fn with_opacity(self, opacity: f32) -> String {
        let alpha = (self.alpha * opacity * 255.0).round() as u8;
        if alpha == 255 {
            self.rgb()
        } else {
            format!("{}{alpha:02x}", self.rgb())
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Plain(Color),
    /// From left to right, places from 0 to 1.
    Gradient(Vec<(f32, Color)>),
}

impl Fill {
    pub fn read(text: &str) -> Option<Self> {
        if let Some(color) = Color::read(text) {
            return Some(Self::Plain(color));
        }
        let stops: Option<Vec<_>> = text
            .split(',')
            .map(|stop| {
                let (place, color) = stop.split_once(':')?;
                let place: f32 = place.trim().parse().ok()?;
                Some((place.clamp(0.0, 1.0), Color::read(color)?))
            })
            .collect();
        Some(Self::Gradient(stops?))
    }

    /// Attributes for an SVG shape, and what has to be defined for them.
    pub fn svg(&self, id: &str) -> (String, String) {
        match self {
            Self::Plain(color) => (
                format!(r#"fill="{}" fill-opacity="{}""#, color.rgb(), color.alpha()),
                String::new(),
            ),
            Self::Gradient(stops) => {
                let mut text = format!(r#"<linearGradient id="{id}">"#);
                for (place, color) in stops {
                    text += &format!(
                        r#"<stop offset="{place}" stop-color="{}" stop-opacity="{}"/>"#,
                        color.rgb(),
                        color.alpha()
                    );
                }
                text += "</linearGradient>";
                (format!(r#"fill="url(#{id})""#), text)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_have_names_and_numbers() {
        assert_eq!(Color::read("darkGray").unwrap().rgb(), "#a9a9a9");
        assert_eq!(Color::read("#f00").unwrap().with_opacity(0.5), "#ff000080");
        assert_eq!(
            Color::read("#11223344").unwrap().with_opacity(1.0),
            "#11223344"
        );
        assert_eq!(Color::read("nothing"), None);
    }

    #[test]
    fn gradients_have_stops() {
        let Some(Fill::Gradient(stops)) = Fill::read("0:#ff0000,0.5:yellow,1:#00ff00") else {
            panic!("no gradient");
        };
        assert_eq!(stops.len(), 3);
        assert_eq!(stops[1], (0.5, Color::read("yellow").unwrap()));
        assert_eq!(Fill::read("0:#ff0000,nothing"), None);
    }
}
