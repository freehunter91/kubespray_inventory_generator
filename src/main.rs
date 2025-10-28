use anyhow::Result;
use k8s_openapi::api::core::v1::{Node, NodeStatus};
use kube::{Api, Client};
use std::collections::HashMap;

/// Kubespray 인벤토리 구성을 위한 노드 정보
#[derive(Debug, Clone)]
struct InventoryNode {
    name: String,
    internal_ip: String,
}

/// 노드의 상태 정보에서 InternalIP를 추출합니다.
fn get_internal_ip(status: &Option<NodeStatus>) -> Result<String> {
    if let Some(status) = status {
        if let Some(addresses) = &status.addresses {
            for addr in addresses {
                if addr.type_ == "InternalIP" {
                    return Ok(addr.address.clone());
                }
            }
        }
    }
    Err(anyhow::anyhow!("Node에 InternalIP가 없습니다."))
}

/// 노드의 레이블을 기반으로 역할을 분류합니다.
fn get_node_roles(labels: &std::collections::BTreeMap<String, String>) -> (bool, bool) {
    let is_control_plane = labels.contains_key("node-role.kubernetes.io/master")
        || labels.contains_key("node-role.kubernetes.io/control-plane");

    let is_etcd = labels.contains_key("node-role.kubernetes.io/etcd");

    (is_control_plane, is_etcd)
}

#[tokio::main]
async fn main() -> Result<()> {
    // 1. Kubeconfig를 로드하여 클라이언트 초기화
    let client = Client::try_default().await?;

    // 2. Node API 객체 생성
    let nodes: Api<Node> = Api::all(client);

    // 3. 역할별 노드를 저장할 벡터
    let mut all_nodes: Vec<InventoryNode> = Vec::new();
    let mut control_plane_nodes: Vec<InventoryNode> = Vec::new();
    let mut etcd_nodes: Vec<InventoryNode> = Vec::new();
    // kube_node 그룹은 일반적으로 모든 노드를 포함합니다.
    let mut kube_nodes: Vec<InventoryNode> = Vec::new();

    // 4. 모든 노드 리스트 가져오기
    println!("Fetching nodes from cluster...");
    for node in nodes.list(&Default::default()).await? {
        let node_name = node
            .metadata
            .name
            .clone()
            .unwrap_or_else(|| "unknown-node".to_string());

        // 4-1. InternalIP 추출
        let internal_ip = match get_internal_ip(&node.status) {
            Ok(ip) => ip,
            Err(e) => {
                eprintln!(
                    "Warning: 노드 '{}'의 IP를 찾을 수 없습니다. 건너뜁니다. (이유: {})",
                    node_name, e
                );
                continue;
            }
        };

        let inv_node = InventoryNode {
            name: node_name,
            internal_ip,
        };

        // 4-2. 레이블을 기반으로 역할 분류
        if let Some(labels) = &node.metadata.labels {
            let (is_control_plane, is_etcd) = get_node_roles(labels);

            if is_control_plane {
                control_plane_nodes.push(inv_node.clone());
            }
            if is_etcd {
                etcd_nodes.push(inv_node.clone());
            }
        }

        // 4-3. 모든 노드를 all_nodes와 kube_nodes에 추가
        all_nodes.push(inv_node.clone());
        kube_nodes.push(inv_node);
    }

    // 5. Kubespray 인벤토리 형식으로 문자열 생성
    let mut inventory_output = String::new();

    // [all] 섹션
    inventory_output.push_str("[all]\n");
    for node in &all_nodes {
        inventory_output.push_str(&format!(
            "{} ansible_host={} ip={}\n",
            node.name, node.internal_ip, node.internal_ip
        ));
    }
    inventory_output.push('\n');

    // [kube_control_plane] 섹션
    inventory_output.push_str("[kube_control_plane]\n");
    for node in &control_plane_nodes {
        inventory_output.push_str(&node.name);
        inventory_output.push('\n');
    }
    inventory_output.push('\n');

    // [etcd] 섹션
    inventory_output.push_str("[etcd]\n");
    for node in &etcd_nodes {
        inventory_output.push_str(&node.name);
        inventory_output.push('\n');
    }
    inventory_output.push('\n');

    // [kube_node] 섹션 (모든 노드 포함)
    inventory_output.push_str("[kube_node]\n");
    for node in &kube_nodes {
        inventory_output.push_str(&node.name);
        inventory_output.push('\n');
    }
    inventory_output.push('\n');

    // [k8s_cluster:children] 섹션
    inventory_output.push_str("[k8s_cluster:children]\n");
    inventory_output.push_str("kube_control_plane\n");
    inventory_output.push_str("kube_node\n");
    inventory_output.push('\n');

    // 6. 결과 출력
    println!("\n--- Kubespray Inventory ---");
    println!("{}", inventory_output);
    println!("---------------------------\n");

    // 파일로 저장 (선택 사항)
    // std::fs::write("inventory.ini", inventory_output)?;
    // println!("'inventory.ini' 파일로 저장되었습니다.");

    Ok(())
}
