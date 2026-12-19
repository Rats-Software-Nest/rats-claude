//! O seletor de tema do ``F9``: uma caixa por cima da tela com os temas do rtc e os da pasta
//! ``~/.config/rats/claude/temas/`` (``rats_claude::temas``), relida toda vez que a caixa abre.
//!
//! O destaque é uma prévia: a tela inteira já muda para o tema dele, antes do Enter. O Enter fica
//! com o tema e o guarda para as próximas aberturas; o ``esc``, o ``F9`` de novo ou um clique fora
//! voltam ao tema de antes, sem guardar nada.
//!
//! No modo janela, a borda fora da grade (menos de uma célula) só muda no Enter: trocar a cor
//! dela pede uma tela nova, e fazer isso a cada seta daria um tranco.

use crossterm::event::{KeyCode, KeyEvent};
use rats_claude::tema::{Matizes, Paleta};
use rats_claude::temas::{self, Lista};

use super::{App, Sev};

pub struct SeletorTemas {
    pub lista: Lista,
    /// O tema em destaque, que a tela mostra como prévia.
    pub destaque: usize,
    /// O primeiro tema visível, quando a lista não cabe na caixa.
    pub rolagem: usize,
    /// Quantos temas a caixa mostra: o passo do ``PgUp`` e do ``PgDn``.
    pub pagina: usize,
    /// O tema de quando a caixa abriu: o ``esc`` volta a ele.
    antes: (Paleta, Option<Matizes>),
}

impl App {
    /// A pasta dos temas da pessoa, a mesma para todas as contas.
    pub fn pasta_temas(&self) -> std::path::PathBuf {
        temas::pasta(&self.cfg.base_contas.config)
    }

    /// Veste a tela com ``paleta``: o que foi desenhado com as cores velhas sai do cache, e os
    /// terminais, à vista ou não, respondem as perguntas de cor com as novas.
    pub fn vestir(&mut self, paleta: Paleta, matizes: Option<Matizes>) {
        if (paleta, matizes) == (self.paleta, self.matizes) {
            return;
        }
        self.paleta = paleta;
        self.matizes = matizes;
        self.tema += 1;
        let cores = rats_claude::terminal::CoresRespondidas::do_tema(&paleta, &rats_claude::tema::cores_terminal_de(&paleta, matizes.as_ref()));
        for t in self.terminais.values() {
            t.terminal.informar_cores(cores);
        }
        self.sujo = true;
    }

    /// ``F9``: abre a caixa com o destaque no tema em uso; com ela aberta, fecha sem trocar.
    pub fn abrir_temas(&mut self) {
        if self.seletor_temas.is_some() {
            return self.cancelar_temas();
        }
        let lista = temas::listar(&self.pasta_temas());
        let em_uso = lista.temas.iter().position(|t| t.id == self.fosforo);
        let antes = (self.paleta, self.matizes);
        self.seletor_temas = Some(SeletorTemas { lista, destaque: em_uso.unwrap_or(0), rolagem: 0, pagina: 1, antes });
        // A tela já mostra o tema em destaque, como em qualquer destaque: o arquivo do tema em uso
        // pode ter mudado desde que foi lido, e se ele saiu da lista (sumiu ou estragou), o
        // destaque cai no primeiro.
        self.destacar_tema(em_uso.unwrap_or(0));
        self.sujo = true;
    }

    /// Leva o destaque para ``i`` e mostra a prévia do tema dele.
    pub fn destacar_tema(&mut self, i: usize) {
        let Some(s) = self.seletor_temas.as_mut() else { return };
        let Some(t) = s.lista.temas.get(i.min(s.lista.temas.len().saturating_sub(1))) else { return };
        s.destaque = i.min(s.lista.temas.len() - 1);
        let (paleta, matizes) = (t.paleta, t.matizes);
        self.vestir(paleta, matizes);
    }

    /// Enter: fica com o tema em destaque e o guarda para as próximas aberturas.
    pub fn confirmar_tema(&mut self) {
        let Some(s) = self.seletor_temas.take() else { return };
        let Some(t) = s.lista.temas.get(s.destaque).cloned() else { return };
        self.vestir(t.paleta, t.matizes);
        self.fosforo = t.id.clone();
        self.sujo = true;
        match temas::gravar_escolhido(&temas::arquivo_escolhido(&self.cfg.base_contas.config), &t.id) {
            Ok(()) => self.notificar(format!("tema {}", t.nome), Sev::Info),
            Err(e) => self.notificar(format!("tema {}, mas não consegui guardar a escolha: {e}", t.nome), Sev::Aviso),
        }
    }

    /// ``esc``: fecha e volta ao tema de quando a caixa abriu.
    pub fn cancelar_temas(&mut self) {
        let Some(s) = self.seletor_temas.take() else { return };
        self.vestir(s.antes.0, s.antes.1);
        self.sujo = true;
    }

    /// As teclas, enquanto a caixa está aberta: ela fica por cima de tudo e pega todas.
    pub fn tecla_temas(&mut self, k: KeyEvent) {
        let Some(s) = self.seletor_temas.as_ref() else { return };
        let (i, total, pagina) = (s.destaque, s.lista.temas.len(), s.pagina);
        match k.code {
            KeyCode::Up => self.destacar_tema(i.saturating_sub(1)),
            KeyCode::Down => self.destacar_tema(i + 1),
            KeyCode::PageUp => self.destacar_tema(i.saturating_sub(pagina)),
            KeyCode::PageDown => self.destacar_tema(i + pagina),
            KeyCode::Home => self.destacar_tema(0),
            KeyCode::End => self.destacar_tema(total.saturating_sub(1)),
            KeyCode::Enter => self.confirmar_tema(),
            KeyCode::Esc | KeyCode::F(9) | KeyCode::Char('q') => self.cancelar_temas(),
            _ => {}
        }
    }
}
