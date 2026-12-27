// Written by crates/mapalicious/src/web.rs. Do not edit.
export const N = 128;
export const QUANTUM = 2 ** -19;
export const WIDTH = 1.7320508075688772; // of the rectangle, whose height is 1
export const CORNERS = [[1, 1, 1], [1, -1, -1], [-1, 1, -1], [-1, -1, 1]];
// Each: the first corner in face sides, the direction, and the corners.
export const FACES = [[0, 0, 1, 3, 2, 0], [0, 0, -1, 3, 2, 0], [0, 1, 1, 0, 1, 3], [0, -1, -1, 0, 1, 3], [1, 0, 1, 2, 3, 1], [-1, 0, -1, 2, 3, 1], [1, 1, 1, 1, 0, 2], [-1, -1, -1, 1, 0, 2]];
