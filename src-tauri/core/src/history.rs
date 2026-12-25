use std::collections::VecDeque;

const MAX_ITEMS: usize = 5;
const MENU_LABEL_CHARS: usize = 40;

// Последние диктовки живут только в памяти: на диск текст пользователя не пишем.
#[derive(Debug, Default)]
pub struct RecentTranscripts {
    items: VecDeque<String>,
}

impl RecentTranscripts {
    pub fn push(&mut self, text: &str) {
        self.items.retain(|item| item != text);
        self.items.push_front(text.to_string());
        self.items.truncate(MAX_ITEMS);
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.items.get(index).map(String::as_str)
    }

    pub fn menu_labels(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|text| {
                let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if line.chars().count() <= MENU_LABEL_CHARS {
                    return line;
                }
                let cut: String = line.chars().take(MENU_LABEL_CHARS).collect();
                format!("{}…", cut.trim_end())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_offers_the_latest_dictations_as_short_single_line_labels() {
        let mut recent = RecentTranscripts::default();
        assert!(recent.menu_labels().is_empty());

        let long = "Коллеги, добрый день!\nПо итогам встречи договорились созвониться в пятницу.";
        for text in ["Раз.", "Два.", "Три.", "Четыре.", "Пять.", long] {
            recent.push(text);
        }
        assert_eq!(
            recent.menu_labels(),
            vec![
                "Коллеги, добрый день! По итогам встречи…",
                "Пять.",
                "Четыре.",
                "Три.",
                "Два."
            ]
        );
        // В буфер уходит полный исходный текст, а не подпись из меню.
        assert_eq!(recent.get(0), Some(long));

        // Повтор поднимается наверх, а не занимает второе место.
        recent.push("Три.");
        assert_eq!(recent.get(0), Some("Три."));
        assert_eq!(recent.menu_labels().len(), 5);
    }
}
