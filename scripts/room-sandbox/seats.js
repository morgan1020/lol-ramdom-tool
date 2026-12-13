export const seats = ['狐小七#TW1', '小麥茶#TW2', '秋刀魚#TW3', '安妮塔#TW4', '檸檬糖#TW5'];

export function sandboxSeats(tag) {
  if (!tag) return seats;
  if (!/^[a-f0-9]{12}$/.test(tag)) throw new Error('無效的沙盒識別碼');
  return seats.map(seat => seat + tag);
}
