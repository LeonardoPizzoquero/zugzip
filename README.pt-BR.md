# zugzip

[![ci](https://github.com/LeonardoPizzoquero/zugzip/actions/workflows/ci.yml/badge.svg)](https://github.com/LeonardoPizzoquero/zugzip/actions/workflows/ci.yml)

Deixa os arquivos de partidas que o [Lichess publica](https://database.lichess.org) com cerca de um quarto do tamanho e devolve exatamente o mesmo texto.

*[English](README.md)*

```console
$ zugzip pack games.pgn -b 22
134.2 MB of text -> 4.5 MB in 39.8 s: 59012 games, 5 pieces kept as text

$ zugzip unpack games.pgn.zug
4.5 MB -> 134.2 MB of text in 16.9 s, checksums right
```

O programa joga cada partida e adivinha cada lance, cada relógio e cada avaliação antes de ler. O que foi bem adivinhado quase não ocupa
espaço.

## Resultados

Três pedaços do meio de meses que não foram usados para construir o programa, abertos uma única vez, depois de ele pronto. Os tamanhos
são de arquivos reais, e cada um foi restaurado e comparado com o original:

| Mês | Partidas | Texto | Publicado (`.zst`) | `zstd -22 --long` | `xz -9e` | **zugzip** | Menor que o publicado |
|---|---|---|---|---|---|---|---|
| 2018-05 | 15.647 | 33.554.432 | 4.716.717 | 4.561.837 | 4.310.516 | **1.121.154** | 76,2% |
| 2023-09 | 29.090 | 67.108.864 | 9.378.848 | 8.809.443 | 8.221.700 | **2.082.018** | 77,8% |
| 2026-08 | 14.279 | 33.554.432 | 4.748.198 | 4.626.006 | 4.311.156 | **1.103.903** | 76,8% |

`python benchmarks/exam.py` repete a prova.

| Em um Ryzen 5 3500X, com 6 threads | Partidas por minuto |
|---|---|
| Compactar, `--no-check` | 216.000 |
| Compactar | 89.000 |
| Restaurar | 209.000 |

Um mês de 2026 tem cerca de 94 milhões de partidas e 30 GB. Por esses números, medidos em pedaços e não em um mês inteiro, ele ocuparia
cerca de 7 GB e levaria de 7 a 8 horas para restaurar e 18 para compactar.

## Limites

- **É lento.** O `zstd` restaura as mesmas partidas cerca de cem vezes mais rápido. O zugzip serve para guardar e enviar arquivos, não
  para ler todo dia.
- **O que volta é o texto**, `.pgn`. Compactá-lo de novo com `zstd` pode não dar o mesmo `.zst` que o Lichess publicou.
- Só o xadrez padrão do Lichess fica pequeno assim. Variantes, partidas a partir de uma posição e PGN de outros lugares também voltam
  idênticos, mas são guardados como texto comum, o que é mais lento e ocupa muito mais (em um teste, 21% menos que o `xz -9e`).
- Não há busca nem acesso direto a uma partida: o menor pedaço que se restaura é um bloco de 64 MB de texto.
- Até 900 MB de memória com 6 threads. `-b 16` usa menos e compacta um pouco pior.

## Instalar

```sh
pip install zugzip          # ou: uvx zugzip pack partidas.pgn.zst
```

As [versões publicadas](https://github.com/LeonardoPizzoquero/zugzip/releases) têm o programa sozinho, sem Python, para Windows, Linux e
macOS. Com Rust 1.88 ou mais novo: `cargo install --git https://github.com/LeonardoPizzoquero/zugzip`.

## Usar

```sh
zugzip pack partidas.pgn.zst      # partidas.pgn.zug; lê .pgn e .pgn.zst
zugzip unpack partidas.pgn.zug    # partidas.pgn
zugzip test partidas.pgn.zug      # confere o arquivo sem salvar nada
zugzip unpack partidas.pgn.zug -o - | grep "Queen's Gambit"
```

O `pack` restaura cada bloco e compara antes de seguir; `--no-check` pula isso e leva metade do tempo. `zugzip --help` lista o resto.

No Python, um arquivo compactado abre como um arquivo de texto, sem salvar o texto. Funciona com o
[python-chess](https://python-chess.readthedocs.io):

```python
import chess.pgn
import zugzip

zugzip.pack_file("partidas.pgn.zst")  # partidas.pgn.zug

with zugzip.open("partidas.pgn.zug") as arquivo:
    while partida := chess.pgn.read_game(arquivo):
        print(partida.headers["Opening"])
```

`unpack_file` salva o texto, e `pack` e `unpack` trabalham com bytes na memória. Trabalhos longos podem avisar com `progress=`.

Como biblioteca Rust:

```rust
let packed = zugzip::pack(&text);
assert_eq!(zugzip::unpack(&packed)?, text);
```

`pack_stream` e `unpack_stream` trabalham com arquivos de qualquer tamanho.

## Como funciona

1. **Lances, 33% do arquivo final.** Só os lances permitidos são considerados, cerca de 30 na maioria das posições. Cada um ganha uma
   nota por 21 coisas que se pode dizer dele: o que captura, se seria recapturado, se dá xeque, a que distância está do último lance. Os
   pesos começam em zero e aprendem a cada lance. Na abertura, uma memória de posições sabe o que já foi jogado ali. Cada lance ocupa
   cerca de 3 bits.
2. **Relógios, 34%.** O tempo gasto é adivinhado pelos últimos lances dos dois jogadores, pelo tempo restante e por quanto o lance foi
   surpreendente: uma resposta óbvia é rápida.
3. **Nomes, ratings, avaliações, resultados.** Pequenas memórias votam em cada pergunta de sim ou não e aprendem em quem confiar. A
   variação de rating sai dos ratings e do resultado. A abertura sai dos lances e da [lista do Lichess](https://github.com/lichess-org/chess-openings).
4. **Endereços das partidas, 8%.** São letras sorteadas: não há o que adivinhar.
5. Um codificador aritmético transforma tudo em bytes. As contas dão os mesmos bits em qualquer máquina, então um arquivo compactado em
   uma pode ser restaurado em outra.
6. Uma partida que não voltaria exatamente igual é guardada como texto. Cada bloco tem somas de verificação dos dados e do texto.

As porcentagens são de uma amostra de novembro de 2026 usada no desenvolvimento.

## Trabalhos relacionados

- [lichess-org/compression](https://github.com/lichess-org/compression) compacta os lances e relógios no banco de dados do Lichess e abre
  uma partida sozinha, o que o zugzip não faz.
- [Este post](https://lichess.org/forum/community-blog-discussions/ublog-YgugQc42) e o [Aix](https://thomasd.be/2026/02/01/aix-storing-querying-chess-games.html)
  relatam 3,7 e 4,6 bits por lance com outros métodos. São outras partidas, então não é uma comparação.
- O [JDM](https://github.com/jhd3197/JDM) compacta coleções de partidas de torneio. Não foi comparado.

As partidas são do [banco de dados aberto do Lichess](https://database.lichess.org), CC0. O zugzip não é feito pelo Lichess.

O nome junta *zugzwang*, quando qualquer lance piora a posição, e *zip*.

Licença MIT.
