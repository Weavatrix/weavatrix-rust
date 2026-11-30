import { readContract, simulateContract, writeContract } from "viem/actions";
import type { Address, PublicClient, WalletClient } from "viem";
import vaultArtifact from "../../out/Vault.sol/Vault.json";
import tokenArtifact from "../../out/Token.sol/Token.json";

export async function depositAll(wallet: WalletClient, reader: PublicClient, token: Address, vault: Address) {
  const owner = wallet.account!.address;
  const amount = await readContract(reader, {
    address: token,
    abi: tokenArtifact.abi,
    functionName: "balanceOf",
    args: [owner],
  });
  const approval = await simulateContract(reader, {
    address: token, abi: tokenArtifact.abi, functionName: "approve", args: [vault, amount], account: owner,
  });
  await writeContract(wallet, approval.request);
  await writeContract(wallet, {
    address: vault,
    abi: vaultArtifact.abi,
    functionName: "deposit",
    args: [amount],
    account: wallet.account!,
    chain: null,
  });
  return amount;
}
