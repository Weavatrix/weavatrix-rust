import { depositAll } from "./mixed";

export async function onDepositClick(wallet: any, reader: any, token: any, vault: any) {
  return depositAll(wallet, reader, token, vault);
}
