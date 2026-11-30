import { writeContract } from "viem/actions";
import type { Address, WalletClient } from "viem";
import vaultArtifact from "../../out/Vault.sol/Vault.json";

export async function deposit(wallet: WalletClient, vault: Address, amount: bigint) {
  return writeContract(wallet, {
    address: vault,
    abi: vaultArtifact.abi,
    functionName: "deposit",
    args: [amount],
    account: wallet.account!,
    chain: null,
  });
}
