int golden_game_score(int score);

int golden_c_add(int a, int b) {
    return a + b;
}

int golden_c_callback(void) {
    return golden_game_score(40);
}
