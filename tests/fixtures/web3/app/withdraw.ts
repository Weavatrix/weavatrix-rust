import { writeContract } from "viem/actions";
import type { Address, WalletClient } from "viem";
import { vaultAbi } from "./abis/Vault.json";

export async function withdraw(wallet: WalletClient, vault: Address, amount: bigint) {
  return writeContract(wallet, {
    address: vault,
    abi: vaultAbi,
    functionName: "withdraw",
    args: [amount],
    account: wallet.account!,
    chain: null,
  });
}
